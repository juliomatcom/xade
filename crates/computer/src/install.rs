//! Downloads the pinned driver into `<data dir>/computer/cua-driver/<version>/`, only when the
//! user asks. The folder appears whole or not at all.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::manifest::{asset_for, Archive, Asset, BUNDLE_ID, TEAM_IDS, VERSION};
use crate::ComputerError;

/// How to run the driver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Driver {
    pub program: PathBuf,
    /// Arguments in front of every command (tests run a script through an interpreter).
    pub prefix: Vec<String>,
    /// The macOS app bundle; its daemon is launched through it so permissions belong to it.
    pub app: Option<PathBuf>,
}

fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("computer").join("cua-driver").join(VERSION)
}

fn driver_in(dir: &Path) -> Driver {
    if cfg!(target_os = "macos") {
        let app = dir.join("CuaDriver.app");
        Driver {
            program: app.join("Contents").join("MacOS").join("cua-driver"),
            prefix: Vec::new(),
            app: Some(app),
        }
    } else {
        let name = if cfg!(windows) {
            "cua-driver.exe"
        } else {
            "cua-driver"
        };
        Driver {
            program: dir.join(name),
            prefix: Vec::new(),
            app: None,
        }
    }
}

pub(crate) fn installed(data_dir: &Path) -> Option<Driver> {
    let driver = driver_in(&dir(data_dir));
    driver.program.is_file().then_some(driver)
}

/// Fails unless `app` is intact and signed by the driver's own publisher.
pub(crate) fn verify_signature(app: &Path) -> Result<(), ComputerError> {
    let run = |args: &[&str]| {
        Command::new("/usr/bin/codesign")
            .args(args)
            .arg(app)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| ComputerError::io("running codesign", e))
    };
    let verified = run(&["--verify", "--deep", "--strict"])?;
    if !verified.status.success() {
        return Err(ComputerError::Signature(
            String::from_utf8_lossy(&verified.stderr).trim().to_string(),
        ));
    }
    // `codesign -dv` reports on stderr.
    check_identity(&String::from_utf8_lossy(&run(&["-dv"])?.stderr))
}

fn check_identity(report: &str) -> Result<(), ComputerError> {
    let field = |name: &str| {
        report
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
            .map(str::trim)
            .unwrap_or_default()
    };
    let (identifier, team) = (field("Identifier"), field("TeamIdentifier"));
    if identifier == BUNDLE_ID && TEAM_IDS.contains(&team) {
        Ok(())
    } else {
        Err(ComputerError::Signature(format!(
            "identifier {identifier:?}, team {team:?}"
        )))
    }
}

/// Downloads, checks and unpacks the driver. `progress` gets `(bytes so far, total)`.
pub(crate) fn install(
    data_dir: &Path,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<Driver, ComputerError> {
    if let Some(driver) = installed(data_dir) {
        return Ok(driver);
    }
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let asset = asset_for(os, arch)
        .ok_or_else(|| ComputerError::UnsupportedPlatform(format!("{os} {arch}")))?;
    let dest = dir(data_dir);
    let parent = dest.parent().unwrap_or(data_dir);
    std::fs::create_dir_all(parent).map_err(|e| ComputerError::io("creating a folder", e))?;
    let archive = parent.join(format!("{}.part", asset.name));
    let staging = parent.join(format!("{VERSION}.tmp"));
    let done = download(&asset, &archive, progress, cancel)
        .and_then(|()| place(&asset, &archive, &staging, &dest));
    // Leftovers of a failed run are removed either way.
    let _ = std::fs::remove_file(&archive);
    let _ = std::fs::remove_dir_all(&staging);
    done?;
    installed(data_dir)
        .ok_or_else(|| ComputerError::UnsafeArchive("the archive does not hold the driver".into()))
}

fn download(
    asset: &Asset,
    to: &Path,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<(), ComputerError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(5)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .user_agent("Xade")
        .build()
        .into();
    let mut response = agent
        .get(asset.url())
        .call()
        .map_err(|e| ComputerError::Download(e.to_string()))?;
    let mut body = response.body_mut().as_reader();
    let mut file = File::create(to).map_err(|e| ComputerError::io("creating the download", e))?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0; 256 * 1024];
    let mut got = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(ComputerError::Cancelled);
        }
        let n = body
            .read(&mut chunk)
            .map_err(|e| ComputerError::Download(e.to_string()))?;
        if n == 0 {
            break;
        }
        got += n as u64;
        if got > asset.size_bytes {
            return Err(ComputerError::Checksum);
        }
        hasher.update(&chunk[..n]);
        file.write_all(&chunk[..n])
            .map_err(|e| ComputerError::io("saving the download", e))?;
        progress(got, asset.size_bytes);
    }
    if hex::encode(hasher.finalize()) == asset.sha256 {
        Ok(())
    } else {
        Err(ComputerError::Checksum)
    }
}

fn place(asset: &Asset, archive: &Path, staging: &Path, dest: &Path) -> Result<(), ComputerError> {
    let _ = std::fs::remove_dir_all(staging);
    unpack(asset.kind, archive, staging)?;
    let root = asset
        .root
        .map_or_else(|| staging.to_path_buf(), |r| staging.join(r));
    if cfg!(target_os = "macos") {
        verify_signature(&root.join("CuaDriver.app"))?;
    }
    let _ = std::fs::remove_dir_all(dest);
    std::fs::rename(&root, dest).map_err(|e| ComputerError::io("installing the driver", e))
}

/// A relative path with plain components only.
fn safe(path: &Path) -> Result<PathBuf, ComputerError> {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::CurDir => {}
            _ => return Err(ComputerError::UnsafeArchive(path.display().to_string())),
        }
    }
    Ok(out)
}

fn write_file(path: &Path, data: &mut dyn Read, executable: bool) -> Result<(), ComputerError> {
    let io = |e| ComputerError::io("unpacking the driver", e);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let mut file = File::create(path).map_err(io)?;
    std::io::copy(data, &mut file).map_err(io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if executable { 0o755 } else { 0o644 };
        file.set_permissions(std::fs::Permissions::from_mode(mode))
            .map_err(io)?;
    }
    #[cfg(not(unix))]
    let _ = executable;
    Ok(())
}

/// Folders and regular files only: the pinned archives hold no links.
fn unpack(kind: Archive, archive: &Path, dest: &Path) -> Result<(), ComputerError> {
    let io = |e| ComputerError::io("unpacking the driver", e);
    let bad = |e: zip::result::ZipError| ComputerError::UnsafeArchive(e.to_string());
    std::fs::create_dir_all(dest).map_err(io)?;
    let file = File::open(archive).map_err(io)?;
    match kind {
        Archive::TarGz => {
            let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
            for entry in tar.entries().map_err(io)? {
                let mut entry = entry.map_err(io)?;
                let kind = entry.header().entry_type();
                if kind.is_pax_global_extensions() {
                    continue;
                }
                let rel = safe(&entry.path().map_err(io)?)?;
                if kind.is_dir() {
                    std::fs::create_dir_all(dest.join(rel)).map_err(io)?;
                } else if kind.is_file() {
                    let executable = entry.header().mode().is_ok_and(|m| m & 0o111 != 0);
                    write_file(&dest.join(rel), &mut entry, executable)?;
                } else {
                    return Err(ComputerError::UnsafeArchive(format!(
                        "link {}",
                        rel.display()
                    )));
                }
            }
        }
        Archive::Zip => {
            let mut zip = zip::ZipArchive::new(file).map_err(bad)?;
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i).map_err(bad)?;
                let rel = safe(Path::new(entry.name().map_err(bad)?.as_ref()))?;
                if entry.is_dir() {
                    std::fs::create_dir_all(dest.join(rel)).map_err(io)?;
                } else if entry.is_symlink() {
                    return Err(ComputerError::UnsafeArchive(format!(
                        "link {}",
                        rel.display()
                    )));
                } else {
                    write_file(&dest.join(rel), &mut entry, true)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tar_gz(at: &Path, name: &[u8], link: bool) {
        let file = File::create(at).unwrap();
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        // Written raw: the builder itself refuses a `..` path.
        header.as_old_mut().name[..name.len()].copy_from_slice(name);
        header.set_size(if link { 0 } else { 2 });
        header.set_mode(0o755);
        if link {
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_link_name("/etc/passwd").unwrap();
        }
        header.set_cksum();
        let data: &[u8] = if link { b"" } else { b"hi" };
        tar.append(&header, data).unwrap();
        tar.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn unpack_keeps_files_and_refuses_escapes_and_links() {
        let tmp = tempfile::tempdir().unwrap();
        let archive = tmp.path().join("a.tar.gz");
        let out = tmp.path().join("out");
        tar_gz(&archive, b"top/cua-driver", false);
        unpack(Archive::TarGz, &archive, &out).unwrap();
        assert_eq!(std::fs::read(out.join("top/cua-driver")).unwrap(), b"hi");
        for (name, link) in [
            (&b"../evil"[..], false),
            (&b"/tmp/evil"[..], false),
            (b"l", true),
        ] {
            tar_gz(&archive, name, link);
            assert!(matches!(
                unpack(Archive::TarGz, &archive, &out),
                Err(ComputerError::UnsafeArchive(_))
            ));
        }
        assert!(!tmp.path().join("evil").exists());
    }

    #[test]
    fn only_the_publishers_signature_is_accepted() {
        let report = |id: &str, team: &str| format!("Identifier={id}\nTeamIdentifier={team}\n");
        assert!(check_identity(&report("com.trycua.driver", "YCK386LBJ7")).is_ok());
        assert!(check_identity(&report("com.trycua.driver", "4YEC26S9KF")).is_ok());
        for bad in [
            report("com.trycua.driver", "not set"),
            report("com.trycua.driver.evil", "YCK386LBJ7"),
            report("com.trycua.driver", "ABCDE12345"),
            String::new(),
        ] {
            assert!(check_identity(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn nothing_is_installed_in_an_empty_data_folder() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(installed(tmp.path()), None);
    }
}
