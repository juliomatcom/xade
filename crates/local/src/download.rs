//! Resumable, checksummed downloads of GGUF shards and the pinned runtimes. Every function here
//! blocks: run it on a worker thread, never the UI thread.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tokio::sync::mpsc::UnboundedSender;

use crate::extract::{extract, make_executable};
use crate::hardware::HardwareInfo;
use crate::hf::{may_send_token, parse_repo_input, GgufVariant};
use crate::runtime_manifest::{
    exe_name, llama_asset, llama_url, opencode_asset, opencode_url, AssetSpec, LLAMA_TAG,
    OPENCODE_VERSION,
};
use crate::store::{
    is_safe_file_name, model_id, write_json, InstalledFile, InstalledModel, LocalModelStore,
    OPENCODE_JSON, RUNTIME_JSON,
};
use crate::LocalError;

const CHUNK: usize = 256 * 1024;
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// Tokens of context a model is installed for; see `fit::DEFAULT_CONTEXT`.
const CONTEXT: u32 = crate::fit::DEFAULT_CONTEXT;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub current_file: String,
    /// 1-based.
    pub file_index: usize,
    pub file_count: usize,
}

pub type ProgressTx = UnboundedSender<DownloadProgress>;

/// Set from any thread to stop a download; it removes its partial file and returns `Cancelled`.
#[derive(Debug, Clone, Default)]
pub struct DownloadCancel(Arc<AtomicBool>);

impl DownloadCancel {
    pub fn new() -> Self {
        Self::default()
    }

    /// A cancel that reads `flag`: another part of the app may already own the switch.
    pub fn from_flag(flag: Arc<AtomicBool>) -> Self {
        Self(flag)
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Sends progress at most every [`PROGRESS_EVERY`], and always the first and last.
struct Reporter<'a> {
    tx: &'a ProgressTx,
    last: Option<Instant>,
    total_bytes: u64,
    file_count: usize,
}

impl Reporter<'_> {
    fn report(&mut self, downloaded: u64, file: &str, index: usize, force: bool) {
        let now = Instant::now();
        if !force
            && self
                .last
                .is_some_and(|t| now.duration_since(t) < PROGRESS_EVERY)
        {
            return;
        }
        self.last = Some(now);
        // The receiver going away just means nobody is watching.
        let _ = self.tx.send(DownloadProgress {
            downloaded_bytes: downloaded.min(self.total_bytes),
            total_bytes: self.total_bytes,
            current_file: file.to_string(),
            file_index: index,
            file_count: self.file_count,
        });
    }
}

/// The HTTP client every download here uses.
pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(5)
        // The token goes to huggingface.co only, never to the CDN a redirect leads to.
        .redirect_auth_headers(ureq::config::RedirectAuthHeaders::Never)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        // A stalled connection errors out (the partial file is kept for a resume); there is no
        // total timeout, since a GGUF takes as long as it takes.
        .timeout_per_read(Some(Duration::from_secs(60)))
        .user_agent("Xade")
        .build()
        .into()
}

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

/// What to fetch and how to check it.
struct Target<'a> {
    url: &'a str,
    dest: &'a Path,
    size: Option<u64>,
    sha256: Option<&'a str>,
}

enum Attempt {
    Done,
    /// The server could not resume; ask again for the whole file.
    Restart,
}

/// Downloads `target.url` to `target.dest` through `<dest>.part`. A partial file is resumed with
/// a `Range` request when the server answers `206`, and restarted on `200`. `on_bytes` gets the
/// bytes of this file so far.
fn download_file(
    agent: &ureq::Agent,
    target: &Target,
    token: Option<&str>,
    cancel: &DownloadCancel,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<(), LocalError> {
    if let Some(size) = target.size {
        if std::fs::metadata(target.dest).is_ok_and(|m| m.is_file() && m.len() == size) {
            on_bytes(size);
            return Ok(());
        }
    }
    if let Some(parent) = target.dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| LocalError::io("creating a folder", e))?;
    }
    for resume in [true, false] {
        if let Attempt::Done = attempt(agent, target, token, cancel, resume, on_bytes)? {
            return Ok(());
        }
    }
    Err(LocalError::Network(
        "the server would not send the file".into(),
    ))
}

fn attempt(
    agent: &ureq::Agent,
    target: &Target,
    token: Option<&str>,
    cancel: &DownloadCancel,
    resume: bool,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<Attempt, LocalError> {
    let part = part_path(target.dest);
    let mut hasher = Sha256::new();
    let mut have = 0u64;
    if resume {
        have = hash_existing(&part, &mut hasher, target.size)?;
    } else {
        remove(&part)?;
    }
    if cancel.is_cancelled() {
        remove(&part)?;
        return Err(LocalError::Cancelled);
    }
    // A partial that is already the whole file needs no request.
    if target.size == Some(have) && have > 0 {
        finish(target, &part, hasher)?;
        return Ok(Attempt::Done);
    }

    let mut request = agent.get(target.url);
    if have > 0 {
        request = request.header("Range", format!("bytes={have}-"));
    }
    if let Some(token) = token.filter(|t| !t.is_empty() && may_send_token(target.url)) {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let mut response = request
        .call()
        .map_err(|e| LocalError::Network(e.to_string()))?;
    let status = response.status().as_u16();
    match status {
        200 => {
            // The whole file, whatever was asked: start over.
            hasher = Sha256::new();
            have = 0;
        }
        206 if have > 0 => {
            let start = response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .and_then(content_range_start);
            if start != Some(have) {
                remove(&part)?;
                return Ok(Attempt::Restart);
            }
        }
        416 => {
            remove(&part)?;
            return Ok(Attempt::Restart);
        }
        401 | 403 => {
            return Err(LocalError::Network(
                "access denied; this repo may be gated (set HF_TOKEN) or private".into(),
            ))
        }
        404 => return Err(LocalError::Network("file not found".into())),
        other => return Err(LocalError::Network(format!("HTTP {other}"))),
    }

    let mut file = if have > 0 {
        OpenOptions::new().append(true).open(&part)
    } else {
        File::create(&part)
    }
    .map_err(|e| LocalError::io("opening the partial file", e))?;
    let mut reader = response.body_mut().as_reader();
    let mut buf = vec![0u8; CHUNK];
    let mut written = have;
    loop {
        if cancel.is_cancelled() {
            drop(file);
            remove(&part)?;
            return Err(LocalError::Cancelled);
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| LocalError::Network(format!("connection lost: {e}")))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| LocalError::io("writing the download", e))?;
        hasher.update(&buf[..n]);
        written += n as u64;
        on_bytes(written);
    }
    file.flush()
        .map_err(|e| LocalError::io("writing the download", e))?;
    drop(file);
    match target.size {
        // Short: keep the partial so the next try resumes it.
        Some(size) if written < size => {
            return Err(LocalError::Network("the download ended early".into()))
        }
        Some(size) if written > size => {
            remove(&part)?;
            return Err(LocalError::Network(
                "the file is larger than expected".into(),
            ));
        }
        _ => {}
    }
    finish(target, &part, hasher)?;
    Ok(Attempt::Done)
}

/// Verifies the checksum and moves the partial file into place.
fn finish(target: &Target, part: &Path, hasher: Sha256) -> Result<(), LocalError> {
    if let Some(expected) = target.sha256 {
        let actual = hex::encode(hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected) {
            remove(part)?;
            let name = target
                .dest
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            return Err(LocalError::ChecksumMismatch(name.into_owned()));
        }
    }
    std::fs::rename(part, target.dest).map_err(|e| LocalError::io("finishing the download", e))
}

/// Feeds a partial file into the hasher; a partial longer than the file is discarded.
fn hash_existing(part: &Path, hasher: &mut Sha256, size: Option<u64>) -> Result<u64, LocalError> {
    let Ok(mut file) = File::open(part) else {
        return Ok(0);
    };
    let len = file
        .metadata()
        .map_err(|e| LocalError::io("reading the partial file", e))?
        .len();
    if size.is_some_and(|s| len > s) {
        drop(file);
        remove(part)?;
        return Ok(0);
    }
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| LocalError::io("reading the partial file", e))?;
        if n == 0 {
            return Ok(len);
        }
        hasher.update(&buf[..n]);
    }
}

fn remove(path: &Path) -> Result<(), LocalError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(LocalError::io("removing a partial file", e)),
    }
}

/// The first byte of `Content-Range: bytes 100-199/200`.
fn content_range_start(value: &str) -> Option<u64> {
    value
        .strip_prefix("bytes ")?
        .split(['-', '/'])
        .next()?
        .trim()
        .parse()
        .ok()
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `Inkling-2-Mini-GGUF` as `Inkling-2-Mini`.
fn display_base(repo: &str) -> &str {
    repo.strip_suffix("-GGUF")
        .or_else(|| repo.strip_suffix("-gguf"))
        .unwrap_or(repo)
}

/// Installs one variant of `repo` (`owner/repo`): every shard downloaded, checked against its
/// LFS hash and renamed into place, then the manifest written. Shards already complete on disk
/// are kept, so an interrupted install continues where it stopped.
pub fn download_model(
    store: &LocalModelStore,
    repo: &str,
    variant: &GgufVariant,
    hf_token: Option<&str>,
    progress: &ProgressTx,
    cancel: &DownloadCancel,
) -> Result<InstalledModel, LocalError> {
    download_model_with(&agent(), store, repo, variant, hf_token, progress, cancel)
}

fn download_model_with(
    agent: &ureq::Agent,
    store: &LocalModelStore,
    repo: &str,
    variant: &GgufVariant,
    hf_token: Option<&str>,
    progress: &ProgressTx,
    cancel: &DownloadCancel,
) -> Result<InstalledModel, LocalError> {
    let (owner, repo_name) = parse_repo_input(repo)?;
    let id = model_id(&owner, &repo_name, &variant.id);
    if let Some(done) = store.find_installed(&id) {
        return Ok(done);
    }
    let dir = store.model_dir(&owner, &repo_name, &variant.id)?;

    // Local names come from the listing's basenames, each checked and unique.
    let mut names: Vec<String> = Vec::new();
    for file in &variant.files {
        // The path is the repo's; it must stay a plain relative path of plain segments.
        if file.path.contains('\\')
            || file
                .path
                .split('/')
                .any(|seg| seg.is_empty() || seg == "." || seg == "..")
        {
            return Err(LocalError::Parse(format!(
                "unsafe file path: {}",
                file.path
            )));
        }
        let name = file.path.rsplit('/').next().unwrap_or(&file.path);
        if !is_safe_file_name(name) || !name.to_ascii_lowercase().ends_with(".gguf") {
            return Err(LocalError::Parse(format!("unsafe file name: {name}")));
        }
        if names.iter().any(|n| n == name) {
            return Err(LocalError::Parse(format!("duplicate file name: {name}")));
        }
        names.push(name.to_string());
    }
    if names.is_empty() {
        return Err(LocalError::Parse("no files to download".into()));
    }
    std::fs::create_dir_all(&dir).map_err(|e| LocalError::io("creating the model folder", e))?;

    let mut reporter = Reporter {
        tx: progress,
        last: None,
        total_bytes: variant.total_bytes,
        file_count: variant.files.len(),
    };
    let mut done_bytes = 0u64;
    for (i, (file, name)) in variant.files.iter().zip(&names).enumerate() {
        let dest = dir.join(name);
        let target = Target {
            url: &file.url,
            dest: &dest,
            size: Some(file.size_bytes),
            sha256: file.sha256.as_deref(),
        };
        reporter.report(done_bytes, name, i + 1, true);
        let base = done_bytes;
        download_file(agent, &target, hf_token, cancel, &mut |n| {
            reporter.report(base + n, name, i + 1, false);
        })?;
        done_bytes += file.size_bytes;
        reporter.report(done_bytes, name, i + 1, true);
    }

    let model = InstalledModel {
        id,
        name: format!("{} ({})", display_base(&repo_name), variant.id),
        repo: format!("{owner}/{repo_name}"),
        quant: variant.id.clone(),
        files: variant
            .files
            .iter()
            .zip(&names)
            .map(|(f, name)| InstalledFile {
                filename: name.clone(),
                size_bytes: f.size_bytes,
                sha256: f.sha256.clone(),
            })
            .collect(),
        total_bytes: variant.total_bytes,
        context_length: CONTEXT,
        installed_at: unix_now(),
        dir,
    };
    // Last: this is what makes the model installed.
    store.write_manifest(&model)?;
    Ok(model)
}

/// Installs the pinned `llama-server` for this machine and returns its path.
pub fn install_runtime(
    store: &LocalModelStore,
    hw: &HardwareInfo,
    progress: &ProgressTx,
    cancel: &DownloadCancel,
) -> Result<PathBuf, LocalError> {
    let spec = llama_asset(hw)?;
    let marker = serde_json::json!({
        "tag": LLAMA_TAG,
        "asset": spec.name,
        "binary": exe_name("llama-server"),
        "sha256": spec.sha256,
    });
    install_archive(
        &agent(),
        &store.downloads_dir(),
        &llama_url(&spec),
        &spec,
        &store.runtime_dir(),
        &exe_name("llama-server"),
        (RUNTIME_JSON, &marker),
        progress,
        cancel,
    )
}

/// Installs the pinned `opencode` and returns its path.
pub fn install_opencode(
    store: &LocalModelStore,
    progress: &ProgressTx,
    cancel: &DownloadCancel,
) -> Result<PathBuf, LocalError> {
    let spec = opencode_asset()?;
    let marker = serde_json::json!({
        "version": OPENCODE_VERSION,
        "asset": spec.name,
        "binary": exe_name("opencode"),
        "sha256": spec.sha256,
    });
    install_archive(
        &agent(),
        &store.downloads_dir(),
        &opencode_url(&spec),
        &spec,
        &store.opencode_dir(),
        &exe_name("opencode"),
        (OPENCODE_JSON, &marker),
        progress,
        cancel,
    )
}

/// Downloads `spec` from `url` into `downloads`, checks it, unpacks it into a fresh folder and
/// swaps that in as `dest`, with `marker` written last. Skips the work when `dest` already holds
/// the binary. The archive's single top folder is dropped, so `binary` is relative to it.
#[allow(clippy::too_many_arguments)]
pub fn install_archive(
    agent: &ureq::Agent,
    downloads: &Path,
    url: &str,
    spec: &AssetSpec,
    dest: &Path,
    binary: &str,
    marker: (&str, &serde_json::Value),
    progress: &ProgressTx,
    cancel: &DownloadCancel,
) -> Result<PathBuf, LocalError> {
    let installed = dest.join(binary);
    if dest.join(marker.0).is_file() && installed.is_file() {
        return Ok(installed);
    }
    let archive = downloads.join(spec.name);
    let target = Target {
        url,
        dest: &archive,
        size: Some(spec.size_bytes),
        sha256: Some(spec.sha256),
    };
    let mut reporter = Reporter {
        tx: progress,
        last: None,
        total_bytes: spec.size_bytes,
        file_count: 1,
    };
    reporter.report(0, spec.name, 1, true);
    download_file(agent, &target, None, cancel, &mut |n| {
        reporter.report(n, spec.name, 1, false);
    })?;
    reporter.report(spec.size_bytes, spec.name, 1, true);

    let name = dest.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dest.with_file_name(format!("{name}.tmp"));
    let unpack = || -> Result<(), LocalError> {
        if tmp.exists() {
            std::fs::remove_dir_all(&tmp).map_err(|e| LocalError::io("clearing a folder", e))?;
        }
        extract(spec.kind, &archive, &tmp)?;
        let binary_path = tmp.join(binary);
        if !binary_path.is_file() {
            return Err(LocalError::UnsafeArchive(format!(
                "the archive has no {binary}"
            )));
        }
        make_executable(&binary_path)?;
        write_json(&tmp.join(marker.0), marker.1)?;
        if dest.exists() {
            std::fs::remove_dir_all(dest).map_err(|e| LocalError::io("clearing a folder", e))?;
        }
        std::fs::rename(&tmp, dest).map_err(|e| LocalError::io("installing", e))
    };
    if let Err(e) = unpack() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    // The archive is large and no longer needed.
    let _ = std::fs::remove_file(&archive);
    Ok(installed)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::hf::GgufFile;
    use crate::runtime_manifest::ArchiveKind;
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Mutex;

    /// One request the mock saw.
    #[derive(Debug, Clone)]
    struct Seen {
        path: String,
        range: Option<String>,
        authorization: Option<String>,
    }

    /// What the mock answers for a path.
    #[derive(Clone)]
    enum Route {
        /// A file; honors `Range` with `206`.
        File(Vec<u8>),
        /// A file that ignores `Range` and always answers `200`.
        IgnoresRange(Vec<u8>),
        Redirect(String),
        Status(u16),
    }

    struct Mock {
        port: u16,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    impl Mock {
        fn start(routes: Vec<(&str, Route)>) -> Mock {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let routes: Vec<(String, Route)> = routes
                .into_iter()
                .map(|(p, r)| (p.to_string(), r))
                .collect();
            let log = seen.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (routes, log) = (routes.clone(), log.clone());
                    std::thread::spawn(move || serve(stream, &routes, &log));
                }
            });
            Mock { port, seen }
        }

        fn url(&self, path: &str) -> String {
            format!("http://127.0.0.1:{}{path}", self.port)
        }

        fn seen(&self) -> Vec<Seen> {
            self.seen.lock().unwrap().clone()
        }
    }

    fn serve(stream: TcpStream, routes: &[(String, Route)], log: &Mutex<Vec<Seen>>) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut request = String::new();
        if reader.read_line(&mut request).unwrap_or(0) == 0 {
            return;
        }
        let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
        let (mut range, mut authorization) = (None, None);
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                break;
            }
            let lower = line.to_ascii_lowercase();
            let value = || line.split_once(':').map(|(_, v)| v.trim().to_string());
            if lower.starts_with("range:") {
                range = value();
            } else if lower.starts_with("authorization:") {
                authorization = value();
            }
        }
        log.lock().unwrap().push(Seen {
            path: path.clone(),
            range: range.clone(),
            authorization,
        });
        let mut out = stream;
        let Some((_, route)) = routes.iter().find(|(p, _)| *p == path) else {
            let _ = out.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            return;
        };
        match route {
            Route::Redirect(to) => {
                let _ = write!(
                    out,
                    "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
            Route::Status(code) => {
                let _ = write!(
                    out,
                    "HTTP/1.1 {code} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
            Route::IgnoresRange(data) => send(&mut out, 200, data, None),
            Route::File(data) => {
                let start = range
                    .as_deref()
                    .and_then(|r| r.strip_prefix("bytes="))
                    .and_then(|r| r.strip_suffix('-'))
                    .and_then(|r| r.parse::<usize>().ok());
                match start {
                    Some(s) if s >= data.len() => {
                        let _ = write!(
                            out,
                            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                    }
                    Some(s) => send(&mut out, 206, &data[s..], Some((s, data.len()))),
                    None => send(&mut out, 200, data, None),
                }
            }
        }
    }

    fn send(out: &mut TcpStream, status: u16, body: &[u8], range: Option<(usize, usize)>) {
        let reason = if status == 206 {
            "Partial Content"
        } else {
            "OK"
        };
        let mut head = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        if let Some((start, total)) = range {
            head.push_str(&format!(
                "Content-Range: bytes {start}-{}/{total}\r\n",
                total - 1
            ));
        }
        head.push_str("\r\n");
        let _ = out.write_all(head.as_bytes());
        let _ = out.write_all(body);
    }

    fn sha(data: &[u8]) -> String {
        hex::encode(Sha256::digest(data))
    }

    /// A deterministic body of `len` bytes.
    fn body(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7 % 251) as u8).collect()
    }

    fn fixture() -> (tempfile::TempDir, LocalModelStore) {
        let tmp = tempfile::tempdir().unwrap();
        let store = LocalModelStore::new(tmp.path().join("local"));
        (tmp, store)
    }

    fn channel() -> (
        ProgressTx,
        tokio::sync::mpsc::UnboundedReceiver<DownloadProgress>,
    ) {
        tokio::sync::mpsc::unbounded_channel()
    }

    fn file(mock: &Mock, name: &str, data: &[u8]) -> GgufFile {
        GgufFile {
            path: format!("dir/{name}"),
            size_bytes: data.len() as u64,
            sha256: Some(sha(data)),
            url: mock.url(&format!("/{name}")),
        }
    }

    fn variant(id: &str, files: Vec<GgufFile>) -> GgufVariant {
        let total = files.iter().map(|f| f.size_bytes).sum();
        GgufVariant {
            id: id.into(),
            quant: crate::hf::bare_quant(id).into(),
            files,
            total_bytes: total,
        }
    }

    fn run(
        store: &LocalModelStore,
        variant: &GgufVariant,
        cancel: &DownloadCancel,
    ) -> (
        Result<InstalledModel, LocalError>,
        tokio::sync::mpsc::UnboundedReceiver<DownloadProgress>,
    ) {
        let (tx, rx) = channel();
        let result = download_model_with(&agent(), store, "o/r-GGUF", variant, None, &tx, cancel);
        (result, rx)
    }

    #[test]
    fn a_full_download_is_checked_installed_and_reported() {
        let (_tmp, store) = fixture();
        let data = body(1_000_000);
        let mock = Mock::start(vec![("/m.gguf", Route::File(data.clone()))]);
        let v = variant("Q4_K_M", vec![file(&mock, "m.gguf", &data)]);
        let (result, mut rx) = run(&store, &v, &DownloadCancel::new());
        let model = result.unwrap();
        assert_eq!(model.id, "o/r-GGUF:Q4_K_M");
        assert_eq!(model.name, "r (Q4_K_M)");
        assert_eq!(std::fs::read(model.first_file()).unwrap(), data);
        assert!(!part_path(&model.first_file()).exists());
        assert_eq!(store.list_installed(), vec![model]);
        let mut last = None;
        while let Ok(p) = rx.try_recv() {
            last = Some(p);
        }
        let last = last.unwrap();
        assert_eq!(last.downloaded_bytes, 1_000_000);
        assert_eq!((last.file_index, last.file_count), (1, 1));
        assert_eq!(last.current_file, "m.gguf");
        // Installing again is a no-op: no second request.
        let before = mock.seen().len();
        run(&store, &v, &DownloadCancel::new()).0.unwrap();
        assert_eq!(mock.seen().len(), before);
    }

    #[test]
    fn a_partial_file_is_resumed_with_a_range_and_still_verified() {
        let (_tmp, store) = fixture();
        let data = body(600_000);
        let mock = Mock::start(vec![("/m.gguf", Route::File(data.clone()))]);
        let v = variant("Q4_K_M", vec![file(&mock, "m.gguf", &data)]);
        let dir = store.model_dir("o", "r-GGUF", "Q4_K_M").unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("m.gguf.part"), &data[..250_000]).unwrap();
        let model = run(&store, &v, &DownloadCancel::new()).0.unwrap();
        assert_eq!(std::fs::read(model.first_file()).unwrap(), data);
        let seen = mock.seen();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].range.as_deref(), Some("bytes=250000-"));
    }

    #[test]
    fn a_server_that_ignores_the_range_restarts_the_file() {
        let (_tmp, store) = fixture();
        let data = body(300_000);
        let mock = Mock::start(vec![("/m.gguf", Route::IgnoresRange(data.clone()))]);
        let v = variant("Q4_K_M", vec![file(&mock, "m.gguf", &data)]);
        let dir = store.model_dir("o", "r-GGUF", "Q4_K_M").unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("m.gguf.part"), &data[..100_000]).unwrap();
        let model = run(&store, &v, &DownloadCancel::new()).0.unwrap();
        assert_eq!(
            std::fs::read(model.first_file()).unwrap(),
            data,
            "no duplicated prefix"
        );
    }

    #[test]
    fn a_wrong_partial_is_caught_by_the_checksum_and_removed() {
        let (_tmp, store) = fixture();
        let data = body(300_000);
        let mock = Mock::start(vec![("/m.gguf", Route::File(data.clone()))]);
        let v = variant("Q4_K_M", vec![file(&mock, "m.gguf", &data)]);
        let dir = store.model_dir("o", "r-GGUF", "Q4_K_M").unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        // A corrupt prefix: the resumed file cannot match the hash.
        std::fs::write(dir.join("m.gguf.part"), vec![9u8; 100_000]).unwrap();
        let err = run(&store, &v, &DownloadCancel::new()).0.unwrap_err();
        assert!(matches!(err, LocalError::ChecksumMismatch(_)), "{err}");
        assert!(!dir.join("m.gguf.part").exists());
        assert!(!dir.join("m.gguf").exists());
        assert!(store.list_installed().is_empty());
    }

    #[test]
    fn a_checksum_mismatch_installs_nothing() {
        let (_tmp, store) = fixture();
        let data = body(200_000);
        let mock = Mock::start(vec![("/m.gguf", Route::File(data.clone()))]);
        let mut f = file(&mock, "m.gguf", &data);
        f.sha256 = Some(sha(b"something else"));
        let v = variant("Q4_K_M", vec![f]);
        let (result, _rx) = run(&store, &v, &DownloadCancel::new());
        assert!(matches!(result, Err(LocalError::ChecksumMismatch(_))));
        let dir = store.model_dir("o", "r-GGUF", "Q4_K_M").unwrap();
        assert!(!dir.join("m.gguf").exists() && !dir.join("m.gguf.part").exists());
        assert!(store.list_installed().is_empty());
    }

    #[test]
    fn cancelling_removes_the_partial_file() {
        let (_tmp, store) = fixture();
        let data = body(2_000_000);
        let mock = Mock::start(vec![("/m.gguf", Route::File(data.clone()))]);
        let v = variant("Q4_K_M", vec![file(&mock, "m.gguf", &data)]);
        let cancel = DownloadCancel::new();
        cancel.cancel();
        let (result, _rx) = run(&store, &v, &cancel);
        assert!(matches!(result, Err(LocalError::Cancelled)));
        let dir = store.model_dir("o", "r-GGUF", "Q4_K_M").unwrap();
        assert!(!dir.join("m.gguf.part").exists() && !dir.join("m.gguf").exists());
        assert!(store.list_installed().is_empty());
    }

    #[test]
    fn cancelling_midway_stops_and_cleans_up() {
        let (_tmp, store) = fixture();
        let data = body(3_000_000);
        let mock = Mock::start(vec![("/m.gguf", Route::File(data.clone()))]);
        let dir = store.model_dir("o", "r-GGUF", "Q4_K_M").unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let cancel = DownloadCancel::new();
        let target = Target {
            url: &mock.url("/m.gguf"),
            dest: &dir.join("m.gguf"),
            size: Some(data.len() as u64),
            sha256: None,
        };
        let result = download_file(&agent(), &target, None, &cancel, &mut |n| {
            if n > 500_000 {
                cancel.cancel();
            }
        });
        assert!(matches!(result, Err(LocalError::Cancelled)));
        assert!(!dir.join("m.gguf.part").exists() && !dir.join("m.gguf").exists());
    }

    #[test]
    fn shards_install_in_order_and_complete_ones_are_kept() {
        let (_tmp, store) = fixture();
        let (a, b) = (body(400_000), body(300_000));
        let mock = Mock::start(vec![
            ("/m-00001-of-00002.gguf", Route::File(a.clone())),
            ("/m-00002-of-00002.gguf", Route::File(b.clone())),
        ]);
        let v = variant(
            "Q6_K",
            vec![
                file(&mock, "m-00001-of-00002.gguf", &a),
                file(&mock, "m-00002-of-00002.gguf", &b),
            ],
        );
        // The first shard is already on disk from an earlier, interrupted install.
        let dir = store.model_dir("o", "r-GGUF", "Q6_K").unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("m-00001-of-00002.gguf"), &a).unwrap();
        let (result, mut rx) = run(&store, &v, &DownloadCancel::new());
        let model = result.unwrap();
        assert_eq!(model.files.len(), 2);
        assert!(model.first_file().ends_with("m-00001-of-00002.gguf"));
        assert_eq!(model.total_bytes, 700_000);
        let paths: Vec<_> = mock.seen().into_iter().map(|s| s.path).collect();
        assert_eq!(paths, ["/m-00002-of-00002.gguf"]);
        let mut last = None;
        while let Ok(p) = rx.try_recv() {
            last = Some(p);
        }
        let last = last.unwrap();
        assert_eq!((last.file_index, last.file_count), (2, 2));
        assert_eq!(last.downloaded_bytes, 700_000);
    }

    #[test]
    fn unsafe_or_duplicate_shard_names_are_refused_before_any_request() {
        let (_tmp, store) = fixture();
        let mock = Mock::start(vec![]);
        let data = b"x".to_vec();
        for paths in [
            vec!["a/..", "ok.gguf"],
            vec!["../x.gguf"],
            vec!["/abs/x.gguf"],
            vec!["a//x.gguf"],
            vec!["./x.gguf"],
            vec!["a/../x.gguf"],
            vec!["a\\x.gguf"],
            vec!["a/b:c.gguf"],
            vec!["a/x.bin"],
            vec!["a/x.gguf", "b/x.gguf"],
        ] {
            let files = paths
                .iter()
                .map(|p| GgufFile {
                    path: (*p).into(),
                    size_bytes: 1,
                    sha256: Some(sha(&data)),
                    url: mock.url("/x"),
                })
                .collect();
            let (result, _rx) = run(&store, &variant("Q4_K_M", files), &DownloadCancel::new());
            assert!(matches!(result, Err(LocalError::Parse(_))), "{paths:?}");
        }
        assert!(mock.seen().is_empty());
        for bad_variant in ["../x", "a/b"] {
            let f = file(&mock, "m.gguf", &data);
            let (result, _rx) = run(
                &store,
                &variant(bad_variant, vec![f]),
                &DownloadCancel::new(),
            );
            assert!(result.is_err(), "{bad_variant}");
        }
    }

    #[test]
    fn http_failures_are_reported_and_leave_nothing_installed() {
        let (_tmp, store) = fixture();
        let mock = Mock::start(vec![
            ("/gone", Route::Status(404)),
            ("/denied", Route::Status(403)),
        ]);
        for (path, text) in [
            ("/gone", "not found"),
            ("/denied", "gated"),
            ("/missing", "not found"),
        ] {
            let f = GgufFile {
                path: "m.gguf".into(),
                size_bytes: 10,
                sha256: None,
                url: mock.url(path),
            };
            let (result, _rx) = run(&store, &variant("Q4_K_M", vec![f]), &DownloadCancel::new());
            let msg = result.unwrap_err().to_string();
            assert!(msg.contains(text), "{path}: {msg}");
        }
        assert!(store.list_installed().is_empty());
    }

    #[test]
    fn the_token_goes_only_to_huggingface_and_is_never_forwarded_on_a_redirect() {
        let (_tmp, store) = fixture();
        let data = body(50_000);
        let cdn = Mock::start(vec![("/blob", Route::File(data.clone()))]);
        let origin = Mock::start(vec![("/m.gguf", Route::Redirect(cdn.url("/blob")))]);
        let f = GgufFile {
            path: "m.gguf".into(),
            size_bytes: data.len() as u64,
            sha256: Some(sha(&data)),
            url: origin.url("/m.gguf"),
        };
        let (tx, _rx) = channel();
        let model = download_model_with(
            &agent(),
            &store,
            "o/r-GGUF",
            &variant("Q4_K_M", vec![f]),
            Some("hf_secret"),
            &tx,
            &DownloadCancel::new(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(model.first_file()).unwrap(),
            data,
            "the redirect was followed"
        );
        // Neither host is huggingface.co, so neither saw the token.
        for seen in origin.seen().into_iter().chain(cdn.seen()) {
            assert_eq!(seen.authorization, None, "{seen:?}");
        }
    }

    // ---- runtime install -----------------------------------------------------------------

    fn tar_gz_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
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

    fn spec_for(archive: &[u8], name: &'static str) -> AssetSpec {
        AssetSpec {
            name,
            sha256: Box::leak(sha(archive).into_boxed_str()),
            size_bytes: archive.len() as u64,
            kind: ArchiveKind::TarGz,
        }
    }

    #[test]
    fn an_archive_is_verified_unpacked_and_swapped_in_with_its_marker_last() {
        let (_tmp, store) = fixture();
        let archive = tar_gz_bytes(&[("pkg/prog", b"#!/bin/sh\n"), ("pkg/libx.so", b"lib")]);
        let mock = Mock::start(vec![("/a.tar.gz", Route::File(archive.clone()))]);
        let spec = spec_for(&archive, "a.tar.gz");
        let dest = store.root().join("runtime").join("tag");
        let marker = serde_json::json!({"tag": "tag"});
        let (tx, _rx) = channel();
        let path = install_archive(
            &agent(),
            &store.downloads_dir(),
            &mock.url("/a.tar.gz"),
            &spec,
            &dest,
            "prog",
            ("runtime.json", &marker),
            &tx,
            &DownloadCancel::new(),
        )
        .unwrap();
        assert_eq!(path, dest.join("prog"));
        assert!(dest.join("runtime.json").is_file() && dest.join("libx.so").is_file());
        assert!(
            !store.downloads_dir().join("a.tar.gz").exists(),
            "archive removed"
        );
        assert!(!store.root().join("runtime").join("tag.tmp").exists());
        // A second call finds it installed and downloads nothing.
        let before = mock.seen().len();
        install_archive(
            &agent(),
            &store.downloads_dir(),
            &mock.url("/a.tar.gz"),
            &spec,
            &dest,
            "prog",
            ("runtime.json", &marker),
            &tx,
            &DownloadCancel::new(),
        )
        .unwrap();
        assert_eq!(mock.seen().len(), before);
    }

    #[test]
    fn a_bad_archive_checksum_or_a_missing_binary_installs_nothing() {
        let (_tmp, store) = fixture();
        let archive = tar_gz_bytes(&[("pkg/other", b"x")]);
        let mock = Mock::start(vec![("/a.tar.gz", Route::File(archive.clone()))]);
        let dest = store.root().join("runtime").join("tag");
        let marker = serde_json::json!({});
        let (tx, _rx) = channel();
        let mut bad = spec_for(&archive, "a.tar.gz");
        bad.sha256 = Box::leak(sha(b"nope").into_boxed_str());
        let err = install_archive(
            &agent(),
            &store.downloads_dir(),
            &mock.url("/a.tar.gz"),
            &bad,
            &dest,
            "prog",
            ("runtime.json", &marker),
            &tx,
            &DownloadCancel::new(),
        )
        .unwrap_err();
        assert!(matches!(err, LocalError::ChecksumMismatch(_)), "{err}");
        assert!(!dest.exists());

        let good = spec_for(&archive, "a.tar.gz");
        let err = install_archive(
            &agent(),
            &store.downloads_dir(),
            &mock.url("/a.tar.gz"),
            &good,
            &dest,
            "prog",
            ("runtime.json", &marker),
            &tx,
            &DownloadCancel::new(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("no prog"), "{err}");
        assert!(!dest.exists());
        assert!(!store.root().join("runtime").join("tag.tmp").exists());
    }

    /// Manual check against the real HuggingFace CDN: the redirect keeps the `Range`, a cancelled
    /// partial resumes with a `206`, and the result matches the LFS hash.
    /// `cargo test -p xade-local live_huggingface -- --ignored --nocapture`
    #[test]
    #[ignore = "needs network and downloads 400 MB"]
    fn live_huggingface_resume_and_checksum() {
        let (owner, repo, path) = (
            "unsloth",
            "Inkling-2-Mini-GGUF",
            "dspark-Inkling-2-Mini-Q8_0_Old.gguf",
        );
        let tree = ureq::get(format!(
            "https://huggingface.co/api/models/{owner}/{repo}/tree/main"
        ))
        .call()
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap();
        let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
        let entry = tree
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["path"] == path)
            .unwrap();
        let size = entry["lfs"]["size"].as_u64().unwrap();
        let oid = entry["lfs"]["oid"].as_str().unwrap().to_string();

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join(path);
        let url = crate::hf::resolve_url(owner, repo, path);
        let target = Target {
            url: &url,
            dest: &dest,
            size: Some(size),
            sha256: Some(&oid),
        };
        // A whole download through the CDN redirect, checked against the LFS hash.
        download_file(&agent(), &target, None, &DownloadCancel::new(), &mut |_| {}).unwrap();
        assert_eq!(std::fs::metadata(&dest).unwrap().len(), size);
        let bytes = std::fs::read(&dest).unwrap();
        assert_eq!(hex::encode(Sha256::digest(&bytes)), oid);

        // Resume from a partial copy of the real bytes through the CDN redirect.
        std::fs::remove_file(&dest).unwrap();
        std::fs::write(part_path(&dest), &bytes[..30_000_000]).unwrap();
        let mut first = None;
        download_file(&agent(), &target, None, &DownloadCancel::new(), &mut |n| {
            first.get_or_insert(n);
        })
        .unwrap();
        assert!(
            first.unwrap() > 30_000_000,
            "resumed after the existing bytes, not from zero"
        );
        assert_eq!(std::fs::read(&dest).unwrap(), bytes);
    }

    #[test]
    fn content_range_start_reads_the_first_byte() {
        assert_eq!(content_range_start("bytes 100-199/200"), Some(100));
        assert_eq!(content_range_start("bytes */200"), None);
        assert_eq!(content_range_start("items 1-2/3"), None);
    }
}
