//! The repo's uncommitted changes (HEAD against the working tree) for the git modal.

use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::time::timeout;

use crate::diff::DiffData;

/// Bigger or binary files are refused rather than buffered into memory.
const MAX_BYTES: u64 = 512 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflict,
}

impl Status {
    pub fn letter(self) -> &'static str {
        match self {
            Status::Modified => "M",
            Status::Added => "A",
            Status::Deleted => "D",
            Status::Renamed => "R",
            Status::Untracked => "U",
            Status::Conflict => "C",
        }
    }
}

/// One changed file, relative to the repo root with `/` separators.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub rel: String,
    pub status: Status,
    /// Where a renamed file came from.
    pub from: Option<String>,
}

/// The changes under one folder of a repo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    /// The repo root, which every `ChangedFile::rel` is relative to.
    pub top: PathBuf,
    /// The folder's own path from the root, `/`-terminated (empty at the root): the part of
    /// each `rel` the tree leaves out.
    pub prefix: String,
    pub files: Vec<ChangedFile>,
}

/// Why listing changes failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListError {
    GitMissing,
    NotARepo,
    Failed(String),
}

fn git_cmd(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    xade_core::proc::LeadGroup::no_window(&mut cmd);
    cmd
}

async fn git_output(dir: &Path, args: &[&str]) -> Result<Output, ListError> {
    let mut cmd = git_cmd(dir, args);
    match timeout(GIT_TIMEOUT, cmd.output()).await {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Err(ListError::GitMissing),
        Ok(Err(e)) => Err(ListError::Failed(e.to_string())),
        Err(_) => Err(ListError::Failed("git command timed out".into())),
    }
}

/// The changed files at or below `dir`, sorted by path. Runs `rev-parse` and `status` concurrently.
pub async fn list(dir: &Path) -> Result<Changes, ListError> {
    let (rev_res, status_res) = tokio::join!(
        git_output(dir, &["rev-parse", "--show-toplevel", "--show-prefix"]),
        git_output(
            dir,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--",
                ".",
            ],
        ),
    );
    let rev = rev_res?;
    if !rev.status.success() {
        return Err(ListError::NotARepo);
    }
    let rev_text = String::from_utf8_lossy(&rev.stdout);
    let mut lines = rev_text.split('\n');
    let top_line = lines.next().unwrap_or_default().trim_end_matches('\r');
    if top_line.is_empty() {
        return Err(ListError::NotARepo);
    }
    // Preserve leading spaces on folder names; only strip CR/LF.
    let prefix = lines
        .next()
        .unwrap_or_default()
        .trim_end_matches('\r')
        .to_string();
    let status = status_res?;
    if !status.status.success() {
        let stderr = String::from_utf8_lossy(&status.stderr);
        let msg = stderr
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("git status failed")
            .trim()
            .to_string();
        return Err(ListError::Failed(msg));
    }
    Ok(Changes {
        top: PathBuf::from(top_line),
        prefix,
        files: parse(&String::from_utf8_lossy(&status.stdout)),
    })
}

/// Parses `git status --porcelain=v1 -z`: `XY path` entries, a renamed or copied one followed
/// by its source path.
fn parse(out: &str) -> Vec<ChangedFile> {
    let mut files = Vec::new();
    let mut parts = out.split('\0');
    while let Some(entry) = parts.next() {
        let (Some(xy), Some(raw_path)) = (entry.get(..2), entry.get(3..)) else {
            continue;
        };
        let mut chars = xy.chars();
        let (x, y) = (chars.next().unwrap_or(' '), chars.next().unwrap_or(' '));
        let renamed = matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C');
        let from = renamed.then(|| parts.next().map(str::to_string)).flatten();
        // Untracked nested git repos end with `/`; strip it so the tree never gets a blank leaf.
        let path = raw_path.trim_end_matches('/');
        if path.is_empty() {
            continue;
        }
        let conflict = matches!(
            (x, y),
            ('D', 'D')
                | ('A', 'U')
                | ('U', 'D')
                | ('U', 'A')
                | ('D', 'U')
                | ('A', 'A')
                | ('U', 'U')
        );
        let status = if x == '?' {
            Status::Untracked
        } else if conflict {
            Status::Conflict
        } else if x == 'D' || y == 'D' {
            Status::Deleted
        } else if renamed {
            Status::Renamed
        } else if x == 'A' {
            Status::Added
        } else {
            Status::Modified
        };
        files.push(ChangedFile {
            rel: path.to_string(),
            status,
            from,
        });
    }
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    files
}

fn decode_text(bytes: Vec<u8>) -> Result<String, String> {
    if bytes.len() as u64 > MAX_BYTES || bytes.contains(&0) {
        return Err("Binary, unreadable or too large to diff".into());
    }
    String::from_utf8(bytes).map_err(|_| "Binary, unreadable or too large to diff".into())
}

/// Reads `HEAD:<rel>` capped at `MAX_BYTES` so large or binary blobs are never buffered or
/// silently treated as empty.
async fn read_head(top: &Path, rel: &str) -> Result<String, String> {
    let spec = format!("HEAD:{rel}");
    let mut cmd = git_cmd(top, &["show", &spec]);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not read HEAD version: {e}"))?;
    let Some(stdout) = child.stdout.take() else {
        return Err("Could not read HEAD version".into());
    };
    let Some(stderr) = child.stderr.take() else {
        return Err("Could not read HEAD version".into());
    };
    let fut = async {
        let mut out_buf = Vec::new();
        let mut err_buf = Vec::new();
        let mut out_reader = stdout.take(MAX_BYTES + 1);
        let mut err_reader = stderr.take(4096);
        let (r_out, r_err) = tokio::join!(
            out_reader.read_to_end(&mut out_buf),
            err_reader.read_to_end(&mut err_buf),
        );
        // Stop waiting if the blob already exceeded the cap.
        if out_buf.len() as u64 > MAX_BYTES {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err("Binary, unreadable or too large to diff".to_string());
        }
        r_out.map_err(|e| format!("Could not read HEAD version: {e}"))?;
        let _ = r_err;
        let status = child
            .wait()
            .await
            .map_err(|e| format!("Could not read HEAD version: {e}"))?;
        if !status.success() {
            let err = String::from_utf8_lossy(&err_buf);
            // File absent from HEAD (e.g., unborn repo, `AD`, or `AA`/`AU`/`UA` conflict).
            if err.contains("does not exist in")
                || err.contains("exists on disk, but not in")
                || err.contains("invalid object name")
                || err.contains("not a valid object name")
            {
                return Ok(String::new());
            }
            return Err("Could not read HEAD version".into());
        }
        decode_text(out_buf)
    };
    timeout(GIT_TIMEOUT, fut)
        .await
        .map_err(|_| "Timed out reading HEAD version".to_string())?
}

fn read_worktree(path: &Path, status: Status) -> Result<String, String> {
    if status == Status::Deleted {
        return Ok(String::new());
    }
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if status == Status::Conflict && e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(String::new());
        }
        Err(_) => return Err("Binary, unreadable or too large to diff".into()),
    };
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(path)
            .map_err(|_| "Binary, unreadable or too large to diff".to_string())?;
        return Ok(target.to_string_lossy().into_owned());
    }
    if meta.is_dir() {
        return Err("Submodule or nested repository".into());
    }
    if meta.len() > MAX_BYTES {
        return Err("Binary, unreadable or too large to diff".into());
    }
    let bytes =
        std::fs::read(path).map_err(|_| "Binary, unreadable or too large to diff".to_string())?;
    decode_text(bytes)
}

/// The diff of one file from HEAD to the working tree, or why there is none.
pub async fn diff(top: &Path, file: &ChangedFile) -> Result<DiffData, String> {
    let path = top.join(&file.rel);
    let old = match file.status {
        Status::Untracked | Status::Added => String::new(),
        _ => {
            let source = file.from.as_deref().unwrap_or(&file.rel);
            read_head(top, source).await?
        }
    };
    let status = file.status;
    tokio::task::spawn_blocking(move || {
        let new = read_worktree(&path, status)?;
        Ok(DiffData::from_texts(&path, &old, &new))
    })
    .await
    .map_err(|_| "Diff task cancelled".to_string())?
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_statuses_renames_conflicts_untracked_and_nested_repos() {
        let out = "M  a.rs\0 M b/c.rs\0?? n.txt\0?? nested/\0R  new.rs\0old.rs\0 D gone.rs\0A  add.rs\0DU conf.rs\0UU both.rs\0";
        let got: Vec<_> = parse(out)
            .into_iter()
            .map(|f| (f.rel, f.status, f.from))
            .collect();
        assert_eq!(
            got,
            vec![
                ("a.rs".into(), Status::Modified, None),
                ("add.rs".into(), Status::Added, None),
                ("b/c.rs".into(), Status::Modified, None),
                ("both.rs".into(), Status::Conflict, None),
                ("conf.rs".into(), Status::Conflict, None),
                ("gone.rs".into(), Status::Deleted, None),
                ("n.txt".into(), Status::Untracked, None),
                ("nested".into(), Status::Untracked, None),
                ("new.rs".into(), Status::Renamed, Some("old.rs".into())),
            ]
        );
    }

    #[tokio::test]
    async fn lists_and_diffs_a_real_repo() {
        let dir = std::env::temp_dir().join(format!("xade-gitchg-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let git = |cwd: &Path, args: &[&str]| {
            assert!(std::process::Command::new("git")
                .arg("-C")
                .arg(cwd)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success());
        };
        git(&dir, &["init", "-q"]);
        std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(dir.join("d.txt"), "bye\n").unwrap();
        std::fs::write(dir.join("bin.dat"), [0u8, 1, 2, 0xff]).unwrap();
        std::fs::create_dir_all(dir.join("sub/deep")).unwrap();
        std::fs::write(dir.join("sub/s.txt"), "s\n").unwrap();
        std::fs::create_dir_all(dir.join(" lead")).unwrap();
        std::fs::write(dir.join(" lead/x.txt"), "x\n").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-qm", "init"]);

        std::fs::write(dir.join("a.txt"), "one\nTWO\n").unwrap();
        std::fs::remove_file(dir.join("d.txt")).unwrap();
        std::fs::remove_file(dir.join("bin.dat")).unwrap();
        std::fs::write(dir.join("n.txt"), "x\n").unwrap();
        std::fs::write(dir.join("sub/s.txt"), "S\n").unwrap();
        std::fs::write(dir.join("sub/deep/new.txt"), "n\n").unwrap();
        std::fs::write(dir.join(" lead/x.txt"), "X\n").unwrap();
        // Untracked nested repo must not create a trailing-slash empty leaf.
        let nested = dir.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        git(&nested, &["init", "-q"]);
        std::fs::write(nested.join("f.txt"), "hi\n").unwrap();

        let scoped = list(&dir.join("sub")).await.expect("a repo");
        let rels: Vec<_> = scoped.files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(rels, ["sub/deep/new.txt", "sub/s.txt"]);
        assert_eq!(scoped.prefix, "sub/");

        let lead = list(&dir.join(" lead")).await.expect("a repo");
        assert_eq!(lead.prefix, " lead/");

        let Changes {
            top, prefix, files, ..
        } = list(&dir).await.expect("a repo");
        assert_eq!(prefix, "");
        let find = |rel: &str| files.iter().find(|f| f.rel == rel).unwrap();
        let (a, d, n, bin, nest) = (
            find("a.txt"),
            find("d.txt"),
            find("n.txt"),
            find("bin.dat"),
            find("nested"),
        );
        let da = diff(&top, a).await.unwrap();
        let dd = diff(&top, d).await.unwrap();
        let dn = diff(&top, n).await.unwrap();
        let dbin = diff(&top, bin).await;
        let dnest = diff(&top, nest).await;

        let outside = std::env::temp_dir().join(format!("xade-norepo-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&outside).unwrap();
        assert_eq!(list(&outside).await, Err(ListError::NotARepo));

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);

        assert_eq!((d.status, n.status), (Status::Deleted, Status::Untracked));
        assert_eq!((da.added, da.removed), (1, 1));
        assert_eq!((dd.added, dd.removed), (0, 1));
        assert_eq!((dn.added, dn.removed), (1, 0));
        assert!(dbin.is_err(), "deleted binary must error, not show +0 -0");
        assert_eq!(dnest.unwrap_err(), "Submodule or nested repository");
    }
}
