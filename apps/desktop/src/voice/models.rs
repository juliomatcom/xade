//! What local transcription needs on disk: the `whisper-cli` binary and a ggml model. The binary
//! is the user's to install; models are pinned downloads Xade fetches only when asked.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::VoiceError;

/// The preset `voice.model` starts as.
pub const DEFAULT_MODEL_ID: &str = "small-q5_1";

/// The whisper.cpp revision the preset URLs are pinned to (see `url!`), so a download never
/// changes under us.
#[cfg(test)]
const REVISION: &str = "5359861c739e955e79d9a303bcbc70fb988958b1";

/// What a model is best for, for the picker to describe (the words are the UI's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelHint {
    /// The default: good quality at a few seconds on a laptop CPU.
    Balanced,
    /// The best quality; worth it when whisper.cpp runs on a GPU.
    Accurate,
    /// The smallest and quickest, for slow machines.
    Light,
}

/// A multilingual ggml model Xade can download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelPreset {
    /// The value of `voice.model`.
    pub id: &'static str,
    /// The model's name as whisper.cpp calls it.
    pub label: &'static str,
    pub filename: &'static str,
    pub url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    pub hint: ModelHint,
}

macro_rules! url {
    ($file:literal) => {
        concat!(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/",
            $file
        )
    };
}

pub const PRESETS: [ModelPreset; 3] = [
    ModelPreset {
        id: "small-q5_1",
        label: "small q5_1",
        filename: "ggml-small-q5_1.bin",
        url: url!("ggml-small-q5_1.bin"),
        size_bytes: 190_085_487,
        sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
        hint: ModelHint::Balanced,
    },
    ModelPreset {
        id: "large-v3-turbo-q5_0",
        label: "large-v3-turbo q5_0",
        filename: "ggml-large-v3-turbo-q5_0.bin",
        url: url!("ggml-large-v3-turbo-q5_0.bin"),
        size_bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        hint: ModelHint::Accurate,
    },
    ModelPreset {
        id: "base",
        label: "base",
        filename: "ggml-base.bin",
        url: url!("ggml-base.bin"),
        size_bytes: 147_951_465,
        sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
        hint: ModelHint::Light,
    },
];

/// The preset a `voice.model` value names, if it names one.
pub fn preset(id: &str) -> Option<&'static ModelPreset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// Where downloaded models live.
pub fn models_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("models")
}

/// The folders a program may live in: `PATH`, plus where installers put it when the app was not
/// started from a shell (a macOS app gets a minimal `PATH`).
fn candidate_dirs() -> Vec<PathBuf> {
    let mut dirs = search_dirs(std::env::var_os("PATH"));
    if let Some(home) = xade_core::proc::home_dir() {
        dirs.push(home.join(".local/bin"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs
}

fn search_dirs(path_var: Option<OsString>) -> Vec<PathBuf> {
    path_var
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default()
}

/// The `whisper-cli` to run, first match wins: `override_path` (`voice.cli_path`) when it names a
/// file; the one beside Xade's own program (the build the macOS app bundle ships); the one Xade
/// installed itself (`runtime::install`); then `whisper-cli` and `whisper-cpp` (what older builds
/// called it) on the usual folders. Homebrew's formula is named `whisper-cpp` but installs
/// `whisper-cli`.
pub fn detect_cli(override_path: Option<&str>, data_dir: &Path) -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    detect_cli_in(
        &candidate_dirs(),
        override_path,
        beside.as_deref(),
        super::runtime::installed_binary(data_dir),
    )
}

fn detect_cli_in(
    dirs: &[PathBuf],
    override_path: Option<&str>,
    beside: Option<&Path>,
    installed: Option<PathBuf>,
) -> Option<PathBuf> {
    let chosen = override_path
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(xade_core::proc::expand_home)
        .filter(|p| p.is_file());
    chosen
        .or_else(|| {
            beside
                .and_then(|dir| xade_core::proc::find_program(&[dir.to_path_buf()], "whisper-cli"))
        })
        .or(installed)
        .or_else(|| {
            ["whisper-cli", "whisper-cpp"]
                .iter()
                .find_map(|name| xade_core::proc::find_program(dirs, name))
        })
}

/// The model file `setting` (`voice.model`) points at, when it is there: a preset's downloaded
/// file, or any file named by path.
pub fn resolve_model(data_dir: &Path, setting: &str) -> Option<PathBuf> {
    let setting = setting.trim();
    let path = match preset(setting) {
        Some(p) => models_dir(data_dir).join(p.filename),
        None if setting.is_empty() => return None,
        None => xade_core::proc::expand_home(setting),
    };
    path.is_file().then_some(path)
}

/// Longest the connection or any single read may stall; a download itself has no time limit.
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// How much arrives between progress reports.
const PROGRESS_STEP: u64 = 256 * 1024;

/// Partial downloads left by a crash are removed once they are this old.
const STALE_PART: Duration = Duration::from_secs(60 * 60);

/// Removes the `*.part` files a crashed or killed download left in the models folder.
pub fn sweep_partial(data_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(models_dir(data_dir)) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| std::time::SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > STALE_PART);
        if old && path.extension().is_some_and(|e| e == "part") {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Downloads `preset` into `<data dir>/models/`, checking its SHA-256 before the file takes its
/// final name. Blocking: run it off the UI thread. `cancel` ends it early; every failure leaves
/// no partial file behind. `on_progress` gets `(bytes so far, total)`.
pub fn download_model(
    preset: &ModelPreset,
    data_dir: &Path,
    cancel: &AtomicBool,
    on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, VoiceError> {
    download_file(
        preset.url,
        &models_dir(data_dir),
        preset.filename,
        preset.size_bytes,
        preset.sha256,
        cancel,
        on_progress,
    )
}

fn download_file(
    url: &str,
    dir: &Path,
    filename: &str,
    size: u64,
    sha256: &str,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, VoiceError> {
    let fail = |what: &str, e: &dyn std::fmt::Display| VoiceError::Download(format!("{what}: {e}"));
    std::fs::create_dir_all(dir).map_err(|e| fail("cannot create the models folder", &e))?;
    let target = dir.join(filename);
    if target.is_file() {
        return Ok(target);
    }
    // Its own name per attempt: a cancelled download still winding down cannot clobber a retry.
    let part = dir.join(format!("{filename}.{}.part", uuid::Uuid::new_v4()));
    let result = fetch_to(url, &part, size, sha256, cancel, &mut on_progress);
    match result {
        Ok(()) => std::fs::rename(&part, &target)
            .map(|()| target)
            .map_err(|e| {
                let _ = std::fs::remove_file(&part);
                fail("cannot save the model", &e)
            }),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

/// Streams `url` into `part`, failing unless exactly `size` bytes arrive with hash `sha256`.
fn fetch_to(
    url: &str,
    part: &Path,
    size: u64,
    sha256: &str,
    cancel: &AtomicBool,
    on_progress: &mut impl FnMut(u64, u64),
) -> Result<(), VoiceError> {
    let fail = |what: &str, e: &dyn std::fmt::Display| VoiceError::Download(format!("{what}: {e}"));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(IDLE_TIMEOUT))
        .timeout_per_read(Some(IDLE_TIMEOUT))
        .user_agent(format!("Xade/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .call()
        .map_err(|e| fail("download failed", &e))?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(size);
    let mut reader = response.body_mut().as_reader();
    let mut file = std::fs::File::create(part).map_err(|e| fail("cannot write the model", &e))?;
    let mut hasher = Sha256::new();
    let (mut done, mut reported) = (0u64, 0u64);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(VoiceError::Cancelled);
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| fail("download interrupted", &e))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        // A server sending more than the pinned size is not sending this model.
        if done > size {
            return Err(VoiceError::Download(
                "the file is larger than expected".into(),
            ));
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(|e| fail("cannot write the model", &e))?;
        if done - reported >= PROGRESS_STEP {
            reported = done;
            on_progress(done, total);
        }
    }
    file.sync_all()
        .map_err(|e| fail("cannot write the model", &e))?;
    if done != size {
        return Err(VoiceError::Download(format!(
            "the file is incomplete ({done} of {size} bytes)"
        )));
    }
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if digest != sha256 {
        return Err(VoiceError::Download(
            "the file does not match its checksum".into(),
        ));
    }
    on_progress(done, total);
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xade-voice-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sha(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// Serves `body` once over HTTP on a free port; `status` is the whole status line text.
    fn serve(status: &'static str, body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m.bin", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                while request.read_line(&mut line).is_ok() && line.trim() != "" {
                    line.clear();
                }
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                // In pieces, so a cancel can land in between.
                for piece in body.chunks(32 * 1024) {
                    if stream.write_all(piece).is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        });
        url
    }

    #[test]
    fn the_presets_are_pinned_multilingual_and_unique() {
        assert_eq!(PRESETS[0].id, DEFAULT_MODEL_ID);
        for p in PRESETS {
            assert!(p
                .url
                .starts_with("https://huggingface.co/ggerganov/whisper.cpp/resolve/"));
            assert!(p.url.contains(REVISION), "{} is not pinned", p.id);
            assert!(p.url.ends_with(p.filename));
            assert_eq!(p.sha256.len(), 64);
            assert!(!p.filename.contains(".en"), "{} is English-only", p.id);
        }
        let mut ids: Vec<_> = PRESETS.iter().map(|p| p.id).collect();
        ids.dedup();
        assert_eq!(ids.len(), 3);
        assert_eq!(preset("base").unwrap().filename, "ggml-base.bin");
        assert!(preset("tiny").is_none());
    }

    #[test]
    fn detect_cli_prefers_the_override_then_whisper_cli_then_whisper_cpp() {
        let a = temp("bin-a");
        let b = temp("bin-b");
        let own = temp("own").join("my-whisper");
        std::fs::write(&own, "").unwrap();
        std::fs::write(b.join("whisper-cpp"), "").unwrap();
        let dirs = vec![a.clone(), b.clone()];
        assert_eq!(
            detect_cli_in(&dirs, None, None, None),
            Some(b.join("whisper-cpp"))
        );
        std::fs::write(b.join("whisper-cli"), "").unwrap();
        assert_eq!(
            detect_cli_in(&dirs, None, None, None),
            Some(b.join("whisper-cli"))
        );
        // whisper-cli wins over a whisper-cpp earlier on the path.
        std::fs::write(a.join("whisper-cpp"), "").unwrap();
        assert_eq!(
            detect_cli_in(&dirs, None, None, None),
            Some(b.join("whisper-cli"))
        );
        let own_str = own.to_str().unwrap();
        assert_eq!(
            detect_cli_in(&dirs, Some(own_str), None, None),
            Some(own.clone())
        );
        // An override that does not exist, or is blank, falls back to the search.
        assert_eq!(
            detect_cli_in(&dirs, Some("/nonexistent/whisper"), None, None),
            Some(b.join("whisper-cli"))
        );
        assert_eq!(
            detect_cli_in(&dirs, Some("  "), None, None),
            Some(b.join("whisper-cli"))
        );
        assert_eq!(detect_cli_in(&[], None, None, None), None);
    }

    #[test]
    fn detect_cli_orders_override_then_beside_xade_then_its_install_then_the_path() {
        let path_dir = temp("order-path");
        let beside = temp("order-beside");
        let installed = temp("order-installed").join("whisper-cli");
        let own = temp("order-own").join("my-whisper");
        for file in [
            path_dir.join("whisper-cli"),
            beside.join("whisper-cli"),
            installed.clone(),
            own.clone(),
        ] {
            std::fs::write(file, "").unwrap();
        }
        let dirs = vec![path_dir.clone()];
        let own_str = own.to_str().unwrap();
        let detect = |over: Option<&str>, beside: Option<&Path>, installed: Option<&PathBuf>| {
            detect_cli_in(&dirs, over, beside, installed.cloned())
        };
        assert_eq!(
            detect(Some(own_str), Some(&beside), Some(&installed)),
            Some(own.clone())
        );
        assert_eq!(
            detect(None, Some(&beside), Some(&installed)),
            Some(beside.join("whisper-cli"))
        );
        assert_eq!(
            detect(None, None, Some(&installed)),
            Some(installed.clone())
        );
        assert_eq!(detect(None, None, None), Some(path_dir.join("whisper-cli")));
        // A folder beside Xade without the program changes nothing.
        let empty = temp("order-empty");
        assert_eq!(
            detect(None, Some(&empty), Some(&installed)),
            Some(installed)
        );
    }

    #[test]
    fn resolve_model_finds_presets_in_the_data_dir_and_custom_files() {
        let data = temp("data");
        assert_eq!(resolve_model(&data, "small-q5_1"), None);
        let dir = models_dir(&data);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ggml-small-q5_1.bin"), "x").unwrap();
        assert_eq!(
            resolve_model(&data, "small-q5_1"),
            Some(dir.join("ggml-small-q5_1.bin"))
        );
        assert_eq!(resolve_model(&data, "base"), None);
        let custom = temp("custom").join("mine.bin");
        std::fs::write(&custom, "x").unwrap();
        assert_eq!(
            resolve_model(&data, custom.to_str().unwrap()),
            Some(custom.clone())
        );
        assert_eq!(resolve_model(&data, "/no/such/model.bin"), None);
        assert_eq!(resolve_model(&data, ""), None);
    }

    #[test]
    fn a_download_is_verified_then_renamed() {
        let body: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let url = serve("200 OK", body.clone());
        let dir = temp("dl-ok");
        let progress = AtomicUsize::new(0);
        let last = std::cell::Cell::new((0, 0));
        let path = download_file(
            &url,
            &dir,
            "m.bin",
            body.len() as u64,
            &sha(&body),
            &AtomicBool::new(false),
            |done, total| {
                progress.fetch_add(1, Ordering::Relaxed);
                last.set((done, total));
            },
        )
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), body);
        assert!(no_parts(&dir));
        assert!(progress.load(Ordering::Relaxed) >= 2);
        assert_eq!(last.get(), (body.len() as u64, body.len() as u64));
    }

    #[test]
    fn a_wrong_hash_size_or_status_leaves_nothing_behind() {
        let body = vec![7u8; 100_000];
        let dir = temp("dl-bad");
        let run = |url: String, size: u64, hash: String| {
            let r = download_file(
                &url,
                &dir,
                "m.bin",
                size,
                &hash,
                &AtomicBool::new(false),
                |_, _| {},
            );
            assert!(!dir.join("m.bin").exists());
            assert!(no_parts(&dir));
            r
        };
        let wrong_hash = run(serve("200 OK", body.clone()), 100_000, sha(b"other"));
        assert!(matches!(wrong_hash, Err(VoiceError::Download(m)) if m.contains("checksum")));
        let too_big = run(serve("200 OK", body.clone()), 50_000, sha(&body));
        assert!(matches!(too_big, Err(VoiceError::Download(m)) if m.contains("larger")));
        let too_small = run(serve("200 OK", body.clone()), 200_000, sha(&body));
        assert!(matches!(too_small, Err(VoiceError::Download(m)) if m.contains("incomplete")));
        let missing = run(serve("404 Not Found", b"nope".to_vec()), 4, sha(b"nope"));
        assert!(matches!(missing, Err(VoiceError::Download(_))));
    }

    /// Whether `dir` holds no partial download.
    fn no_parts(dir: &Path) -> bool {
        std::fs::read_dir(dir).is_ok_and(|entries| {
            entries
                .flatten()
                .all(|e| e.path().extension().is_none_or(|x| x != "part"))
        })
    }

    #[test]
    fn stale_partial_downloads_are_swept_but_fresh_ones_and_models_stay() {
        let data = temp("sweep");
        let dir = models_dir(&data);
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("a.bin.1.part");
        let fresh = dir.join("b.bin.2.part");
        let model = dir.join("ggml-c.bin");
        for f in [&old, &fresh, &model] {
            std::fs::write(f, b"x").unwrap();
        }
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(2 * 60 * 60);
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        sweep_partial(&data);
        assert!(!old.exists() && fresh.exists() && model.exists());
    }

    #[test]
    fn cancelling_a_download_removes_the_part_file() {
        let body = vec![1u8; 3_000_000];
        let url = serve("200 OK", body.clone());
        let dir = temp("dl-cancel");
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let result = download_file(
            &url,
            &dir,
            "m.bin",
            body.len() as u64,
            &sha(&body),
            &cancel,
            move |_, _| flag.store(true, Ordering::Relaxed),
        );
        assert_eq!(result, Err(VoiceError::Cancelled));
        assert!(no_parts(&dir));
        assert!(!dir.join("m.bin").exists());
    }

    #[test]
    fn an_existing_model_is_not_downloaded_again() {
        let dir = temp("dl-have");
        std::fs::write(dir.join("m.bin"), "here").unwrap();
        // Nothing listens on this address; reaching for it would fail.
        let path = download_file(
            "http://127.0.0.1:1/m.bin",
            &dir,
            "m.bin",
            4,
            &sha(b"here"),
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap();
        assert_eq!(path, dir.join("m.bin"));
    }
}
