//! The analysis runner: gathers what changed from git (or from memory), finds the changed
//! symbols, then searches the code around them for references. Every git and `gh` call is async
//! and killed when the analysis is dropped, so a superseded run leaves no process behind.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;

use serde::Deserialize;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::model::*;
use super::symbols::{self, ChangedSymbol, Symbol};
use crate::workspace::diff::model::DiffData;
use crate::workspace::git::changes::{
    git_cmd, git_line, git_output, is_media, parse_diff_name_status, read_rev, read_worktree,
    ChangedFile, Scope, Status,
};
use crate::workspace::scope;

/// The tree of a repo with no commit yet.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// `git grep`, `gh` and `git fetch` may take this long; plain git calls use `git_output`'s own limit.
const SLOW_TIMEOUT: Duration = Duration::from_secs(15);
/// A fetch may move real data over a slow link.
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);
/// Changed files analyzed; the rest count as noise, so a 200-file PR stays quick and legible.
const MAX_FILES: usize = 50;
const MAX_UNTRACKED: usize = 50;
const MAX_REFS_PER_SYMBOL: usize = 50;
/// References kept across the whole graph; those of changed signatures and deletions fill it first.
const MAX_REFS_TOTAL: usize = 80;
/// Distinct symbol names searched for.
const MAX_NAMES: usize = 240;
/// Names per `git grep`.
const GREP_CHUNK: usize = 80;
const MAX_GREP_BYTES: usize = 8 * 1024 * 1024;
const MAX_HITS: usize = 20_000;
/// Files read to find the symbol around each reference; the rest group under their file.
const MAX_REF_FILES: usize = 60;
const MAX_SNIPPET: usize = 160;
const MAX_LINE: usize = 400;
/// Names too common to mean anything when matched by text.
const STOPLIST: [&str; 26] = [
    "new", "default", "from", "into", "send", "run", "get", "set", "len", "is_empty", "fmt",
    "drop", "clone", "eq", "hash", "build", "init", "main", "test", "show", "update", "render",
    "read", "write", "open", "close",
];

/// Analyzes `spec` for the folder `cwd`, which must be inside a repo (a turn may be anywhere).
/// Files are looked at only inside `cwd`.
pub async fn analyze(cwd: &Path, spec: CompareSpec) -> Result<BlastGraph, BlastError> {
    let repo = match open_repo(cwd).await {
        Ok(r) => r,
        Err(BlastError::NotARepo) if matches!(spec, CompareSpec::Turn { .. }) => Repo {
            top: cwd.to_path_buf(),
            cwd: cwd.to_path_buf(),
            prefix: String::new(),
            git: false,
        },
        Err(e) => return Err(e),
    };
    let source = match spec {
        CompareSpec::Turn { files } => turn_source(&repo, files).await,
        CompareSpec::WorkingTree => working_tree_source(&repo).await?,
        CompareSpec::Refs { base, head } => refs_source(&repo, &base, &head).await?,
        CompareSpec::GitHubPr(pr) => pr_source(&repo, &pr).await?,
    };
    Ok(build_graph(&repo, source).await)
}

/// A git command that never asks for a password or an ssh passphrase.
fn git_noninteractive(dir: &Path, args: &[&str]) -> Command {
    let mut all = vec!["-c", "credential.interactive=never"];
    all.extend_from_slice(args);
    let mut cmd = git_cmd(dir, &all);
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    cmd
}

/// Runs a git command whose failure is not fatal (a fetch may fail offline), logging it.
async fn ignore_git_failure(top: &Path, args: &[&str]) {
    let cmd = git_noninteractive(top, args);
    match run(cmd, FETCH_TIMEOUT, BlastError::GitMissing).await {
        Ok(out) if !out.status.success() => {
            tracing::debug!(error = %fail(&out), "blast radius git call failed");
        }
        Err(e) => tracing::debug!(error = %e, "blast radius git call failed"),
        Ok(_) => {}
    }
}

/// Local and remote branch names, sorted, with the default base and current branch when known.
pub async fn list_branches(cwd: &Path, fetch: bool) -> Result<BranchList, BlastError> {
    let repo = open_repo(cwd).await?;
    if fetch {
        ignore_git_failure(&repo.top, &["fetch", "--prune", "--no-tags"]).await;
        if git_line(
            &repo.top,
            &[
                "symbolic-ref",
                "--quiet",
                "--short",
                "refs/remotes/origin/HEAD",
            ],
        )
        .await
        .is_none()
        {
            ignore_git_failure(&repo.top, &["remote", "set-head", "origin", "--auto"]).await;
        }
    }
    let (refs, remotes) = tokio::join!(
        git_output(
            &repo.top,
            &[
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/heads",
                "refs/remotes",
            ],
        ),
        git_output(&repo.top, &["remote"]),
    );
    let refs = refs?;
    if !refs.status.success() {
        return Err(fail(&refs));
    }
    let remotes: BTreeSet<String> = remotes
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .collect()
        })
        .unwrap_or_default();
    let names: BTreeSet<String> = String::from_utf8_lossy(&refs.stdout)
        .lines()
        .map(str::trim)
        // The symbolic `origin/HEAD` (printed `origin` by some git versions) is not a branch.
        .filter(|l| !l.is_empty() && !l.ends_with("/HEAD") && !remotes.contains(*l))
        .map(str::to_string)
        .collect();
    let default_base = match git_line(
        &repo.top,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    )
    .await
    {
        Some(r) if names.contains(&r) => Some(r),
        _ => {
            let mut found = None;
            for remote in &remotes {
                let path = format!("refs/remotes/{remote}/HEAD");
                if let Some(r) =
                    git_line(&repo.top, &["symbolic-ref", "--quiet", "--short", &path]).await
                {
                    if names.contains(&r) {
                        found = Some(r);
                        break;
                    }
                }
            }
            found.or_else(|| {
                ["origin/main", "main", "origin/master", "master"]
                    .iter()
                    .find(|b| names.contains(**b))
                    .map(|b| (*b).to_string())
            })
        }
    };
    let current = match git_line(&repo.top, &["symbolic-ref", "--quiet", "--short", "HEAD"]).await {
        Some(b) if names.contains(&b) => Some(b),
        _ => None,
    };
    Ok(BranchList {
        branches: names.into_iter().collect(),
        default_base,
        current,
    })
}

// ---- Process plumbing ---------------------------------------------------------------------------

fn fail(out: &Output) -> BlastError {
    let line = String::from_utf8_lossy(&out.stderr)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string);
    BlastError::Failed(line.unwrap_or_else(|| crate::i18n::t().workspace.git_base_failed.into()))
}

/// Runs `cmd` to completion, `missing` when its program does not exist.
async fn run(mut cmd: Command, limit: Duration, missing: BlastError) -> Result<Output, BlastError> {
    match timeout(limit, cmd.output()).await {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Err(missing),
        Ok(Err(e)) => Err(BlastError::Failed(e.to_string())),
        Err(_) => Err(BlastError::Failed(
            crate::i18n::t().workspace.git_timed_out.into(),
        )),
    }
}

/// A ref or id typed by the user must not read as an option.
fn safe_arg(s: &str) -> Result<&str, BlastError> {
    if s.is_empty() || s.starts_with('-') || s.contains(['\0', '\n']) {
        return Err(BlastError::Failed(
            crate::i18n::t().workspace.git_base_failed.into(),
        ));
    }
    Ok(s)
}

struct Repo {
    /// The repo root; paths in the graph are relative to it.
    top: PathBuf,
    /// The analyzed folder, the only place files are read from.
    cwd: PathBuf,
    /// `cwd` relative to `top`, `/`-terminated; empty at the root.
    prefix: String,
    /// False for a turn in a folder that is no repo.
    git: bool,
}

impl Repo {
    fn pathspec(&self) -> &str {
        if self.prefix.is_empty() {
            "."
        } else {
            &self.prefix
        }
    }

    /// The file a repo-relative path names in the working tree, when Xade may read it.
    fn readable(&self, rel: &str) -> Option<PathBuf> {
        let inside = rel.strip_prefix(&self.prefix).unwrap_or(rel);
        let abs = self.cwd.join(inside);
        scope::may_read(&abs, &self.cwd).then_some(abs)
    }
}

async fn open_repo(cwd: &Path) -> Result<Repo, BlastError> {
    let out = git_output(cwd, &["rev-parse", "--show-toplevel", "--show-prefix"]).await?;
    if !out.status.success() {
        return Err(BlastError::NotARepo);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.split('\n');
    let top = lines.next().unwrap_or_default().trim_end_matches('\r');
    if top.is_empty() {
        return Err(BlastError::NotARepo);
    }
    let prefix = lines.next().unwrap_or_default().trim_end_matches('\r');
    Ok(Repo {
        top: PathBuf::from(top),
        cwd: cwd.to_path_buf(),
        prefix: prefix.to_string(),
        git: true,
    })
}

// ---- What changed -------------------------------------------------------------------------------

/// Where the new text lives, for the reference search.
enum Side {
    Worktree,
    Rev(String),
}

struct FileInput {
    /// Repo-relative, `/`-separated.
    path: String,
    old: String,
    new: String,
}

struct Source {
    label: String,
    files: Vec<FileInput>,
    noise: usize,
    new_side: Side,
    /// The commit that deleted symbols are searched in.
    base: Option<String>,
    /// True when the files are one turn's edits, not a git diff.
    is_turn: bool,
}

fn is_noise_name(path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    file.ends_with(".lock")
        || matches!(file.as_str(), "package-lock.json" | "pnpm-lock.yaml")
        || file.ends_with(".min.js")
        || file.ends_with(".min.css")
        || file.contains(".generated.")
        || is_media(Path::new(path))
}

/// `git show` for many blobs, a few at a time. Results keep the order of `items` (`(rev, path)`).
async fn show_many(top: &Path, items: &[(String, String)]) -> Vec<Result<String, String>> {
    let mut out: Vec<Result<String, String>> = vec![Err(String::new()); items.len()];
    for (c, chunk) in items.chunks(8).enumerate() {
        let mut set = JoinSet::new();
        for (j, (rev, path)) in chunk.iter().enumerate() {
            let (top, rev, path) = (top.to_path_buf(), rev.clone(), path.clone());
            set.spawn(async move { (c * 8 + j, read_rev(&top, &rev, &path).await) });
        }
        while let Some(done) = set.join_next().await {
            if let Ok((i, res)) = done {
                out[i] = res;
            }
        }
    }
    out
}

/// Where the text of the new side is read from.
enum NewText<'a> {
    Worktree,
    Rev(&'a str),
}

/// Reads both sides of each changed file. Files over the cap, noisy or unreadable (binary, too
/// big, a submodule) are counted, not returned.
async fn load_files(
    repo: &Repo,
    changed: Vec<ChangedFile>,
    old_rev: &str,
    new_text: NewText<'_>,
) -> (Vec<FileInput>, usize) {
    let mut noise = 0;
    let mut changed: Vec<ChangedFile> = changed
        .into_iter()
        .filter(|f| {
            let noisy = is_noise_name(&f.rel);
            noise += usize::from(noisy);
            !noisy
        })
        .collect();
    noise += changed.len().saturating_sub(MAX_FILES);
    changed.truncate(MAX_FILES);
    let old_items: Vec<(String, String)> = changed
        .iter()
        .map(|f| match f.status {
            Status::Added | Status::Untracked => (String::new(), String::new()),
            _ => (
                old_rev.to_string(),
                f.from.clone().unwrap_or_else(|| f.rel.clone()),
            ),
        })
        .collect();
    let new_items: Vec<(String, String)> = match new_text {
        NewText::Rev(rev) => changed
            .iter()
            .map(|f| match f.status {
                Status::Deleted => (String::new(), String::new()),
                _ => (rev.to_string(), f.rel.clone()),
            })
            .collect(),
        NewText::Worktree => Vec::new(),
    };
    let (olds, news) = tokio::join!(
        show_many_skipping_empty(&repo.top, &old_items),
        show_many_skipping_empty(&repo.top, &new_items),
    );
    let mut files = Vec::new();
    for (i, f) in changed.iter().enumerate() {
        let old = if old_items[i].0.is_empty() {
            Ok(String::new())
        } else {
            olds[i].clone()
        };
        let new = match new_text {
            NewText::Worktree => match repo.readable(&f.rel) {
                Some(abs) => read_worktree(&abs, f.status),
                None => Err(String::new()),
            },
            NewText::Rev(_) if new_items[i].0.is_empty() => Ok(String::new()),
            NewText::Rev(_) => news[i].clone(),
        };
        match (old, new) {
            (Ok(old), Ok(new)) => files.push(FileInput {
                path: f.rel.clone(),
                old,
                new,
            }),
            _ => noise += 1,
        }
    }
    (files, noise)
}

/// Like [`show_many`], but entries with an empty rev are not read (their result is `Ok("")`).
async fn show_many_skipping_empty(
    top: &Path,
    items: &[(String, String)],
) -> Vec<Result<String, String>> {
    let wanted: Vec<(String, String)> = items
        .iter()
        .filter(|(r, _)| !r.is_empty())
        .cloned()
        .collect();
    let mut read = show_many(top, &wanted).await.into_iter();
    items
        .iter()
        .map(|(r, _)| {
            if r.is_empty() {
                Ok(String::new())
            } else {
                read.next().unwrap_or_else(|| Err(String::new()))
            }
        })
        .collect()
}

async fn name_status(repo: &Repo, revs: &[&str]) -> Result<Vec<ChangedFile>, BlastError> {
    let mut args = vec!["diff", "--name-status", "-z", "-M"];
    args.extend_from_slice(revs);
    args.extend(["--", repo.pathspec()]);
    let out = run(
        git_cmd(&repo.top, &args),
        SLOW_TIMEOUT,
        BlastError::GitMissing,
    )
    .await?;
    if !out.status.success() {
        return Err(fail(&out));
    }
    Ok(parse_diff_name_status(&String::from_utf8_lossy(
        &out.stdout,
    )))
}

async fn working_tree_source(repo: &Repo) -> Result<Source, BlastError> {
    let unborn = git_line(&repo.top, &["rev-parse", "--verify", "--quiet", "HEAD"])
        .await
        .is_none();
    let base = if unborn { EMPTY_TREE } else { "HEAD" };
    let revs = [base];
    let ls_args = [
        "ls-files",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
        repo.pathspec(),
    ];
    let (tracked, others) =
        tokio::join!(name_status(repo, &revs), git_output(&repo.top, &ls_args),);
    let mut changed = tracked?;
    let others = others?;
    let untracked: Vec<String> = String::from_utf8_lossy(&others.stdout)
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    let extra = untracked.len().saturating_sub(MAX_UNTRACKED);
    changed.extend(
        untracked
            .into_iter()
            .take(MAX_UNTRACKED)
            .map(|rel| ChangedFile {
                rel,
                status: Status::Untracked,
                from: None,
                scope: Scope::Uncommitted,
                base_override: None,
            }),
    );
    let (files, noise) = load_files(repo, changed, base, NewText::Worktree).await;
    Ok(Source {
        label: String::new(),
        files,
        noise: noise + extra,
        new_side: Side::Worktree,
        base: (!unborn).then(|| base.to_string()),
        is_turn: false,
    })
}

/// `merge-base(base, head)` against `head`, both commits already local.
async fn commits_source(
    repo: &Repo,
    base: &str,
    head: &str,
    label: String,
) -> Result<Source, BlastError> {
    let out = run(
        git_cmd(&repo.top, &["merge-base", base, head]),
        SLOW_TIMEOUT,
        BlastError::GitMissing,
    )
    .await?;
    if !out.status.success() {
        return Err(fail(&out));
    }
    let merge_base = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
        .ok_or_else(|| BlastError::Failed(crate::i18n::t().workspace.git_base_failed.into()))?;
    let changed = name_status(repo, &[&merge_base, head]).await?;
    let (files, noise) = load_files(repo, changed, &merge_base, NewText::Rev(head)).await;
    Ok(Source {
        label,
        files,
        noise,
        new_side: Side::Rev(head.to_string()),
        base: Some(merge_base),
        is_turn: false,
    })
}

/// Fetches `r` from its remote when it names one or is missing locally, so `qa` and
/// `origin/qa` both work against a remote the user has not fetched yet.
async fn resolve_ref(repo: &Repo, r: &str) -> String {
    let known: BTreeSet<String> = git_output(&repo.top, &["remote"])
        .await
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if let Some((remote, branch)) = r.split_once('/') {
        if known.contains(remote) {
            let spec = format!("+refs/heads/{branch}:refs/remotes/{remote}/{branch}");
            ignore_git_failure(
                &repo.top,
                &["fetch", "--no-tags", "--no-write-fetch-head", remote, &spec],
            )
            .await;
            return r.to_string();
        }
    }
    if !has_commit(repo, r).await && known.contains("origin") {
        let spec = format!("+refs/heads/{r}:refs/remotes/origin/{r}");
        ignore_git_failure(
            &repo.top,
            &[
                "fetch",
                "--no-tags",
                "--no-write-fetch-head",
                "origin",
                &spec,
            ],
        )
        .await;
        let remote_ref = format!("origin/{r}");
        if has_commit(repo, &remote_ref).await {
            return remote_ref;
        }
    }
    r.to_string()
}

async fn refs_source(repo: &Repo, base: &str, head: &str) -> Result<Source, BlastError> {
    let (base, head) = (safe_arg(base)?, safe_arg(head)?);
    let base_resolved = resolve_ref(repo, base).await;
    let head_resolved = resolve_ref(repo, head).await;
    commits_source(
        repo,
        &base_resolved,
        &head_resolved,
        format!("{base}..{head}"),
    )
    .await
}

async fn turn_source(repo: &Repo, inputs: Vec<TurnFileInput>) -> Source {
    let mut noise = 0;
    let mut files = Vec::new();
    for f in inputs {
        let rel = f.rel_path.replace('\\', "/");
        let path = format!("{}{}", repo.prefix, rel.trim_start_matches("./"));
        if is_noise_name(&path) || files.len() >= MAX_FILES {
            noise += 1;
            continue;
        }
        files.push(FileInput {
            path,
            old: f.old_text,
            new: f.new_text,
        });
    }
    let base = if repo.git {
        git_line(&repo.top, &["rev-parse", "--verify", "--quiet", "HEAD"]).await
    } else {
        None
    };
    Source {
        label: String::new(),
        files,
        noise,
        new_side: Side::Worktree,
        base,
        is_turn: true,
    }
}

// ---- GitHub PRs ---------------------------------------------------------------------------------

#[derive(Deserialize)]
struct PrView {
    #[serde(rename = "baseRefName", default)]
    base_ref_name: String,
    #[serde(rename = "baseRefOid")]
    base_ref_oid: String,
    #[serde(rename = "headRefOid")]
    head_ref_oid: String,
    #[serde(rename = "headRepository")]
    head_repository: Option<PrRepo>,
    #[serde(rename = "headRepositoryOwner")]
    head_repository_owner: Option<PrOwner>,
    number: u64,
    title: String,
    url: String,
}

#[derive(Deserialize)]
struct PrRepo {
    name: String,
}

#[derive(Deserialize)]
struct PrOwner {
    login: String,
}

fn is_sha(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `owner/repo`, lowercase, from a remote URL (`git@host:o/r.git`, `https://host/o/r`, ...).
fn slug_of_url(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    let mut parts = url.rsplit(['/', ':']);
    let (repo, owner) = (parts.next()?, parts.next()?);
    (!repo.is_empty() && !owner.is_empty()).then(|| format!("{owner}/{repo}").to_ascii_lowercase())
}

/// The slug of the repo a PR page URL (`https://host/o/r/pull/12`) belongs to.
fn slug_of_pr_url(url: &str) -> Option<String> {
    let (repo_url, _) = url.rsplit_once("/pull/")?;
    slug_of_url(repo_url)
}

/// `(name, slug)` of each remote of the repo.
async fn remotes(repo: &Repo) -> Vec<(String, String)> {
    let Ok(out) = git_output(&repo.top, &["config", "--get-regexp", r"^remote\..*\.url$"]).await
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let (key, url) = l.split_once(' ')?;
            let name = key.strip_prefix("remote.")?.strip_suffix(".url")?;
            (!name.starts_with('-')).then_some((name.to_string(), slug_of_url(url)?))
        })
        .collect()
}

async fn has_commit(repo: &Repo, sha: &str) -> bool {
    let spec = format!("{sha}^{{commit}}");
    git_output(&repo.top, &["cat-file", "-e", &spec])
        .await
        .is_ok_and(|o| o.status.success())
}

/// Fetches `what` (a commit id or a ref such as `pull/12/head`) from `remote` unless `sha` is
/// already here. Writes objects into `.git`, never asks for a password or an ssh passphrase.
async fn ensure_commit(repo: &Repo, remote: &str, what: &str, sha: &str) -> Result<(), BlastError> {
    if has_commit(repo, sha).await {
        return Ok(());
    }
    let cmd = git_noninteractive(
        &repo.top,
        &["fetch", "--no-tags", "--no-write-fetch-head", remote, what],
    );
    let out = run(cmd, FETCH_TIMEOUT, BlastError::GitMissing).await?;
    if !out.status.success() {
        return Err(fail(&out));
    }
    // A ref moves on: only the commit the PR showed is what the graph is about.
    if has_commit(repo, sha).await {
        Ok(())
    } else {
        Err(BlastError::PrNotLocal)
    }
}

/// Fetches the PR's base commit, falling back to its base branch name when the commit id is gone.
async fn ensure_base(repo: &Repo, remote: &str, pr: &PrView) -> Result<(), BlastError> {
    match ensure_commit(repo, remote, &pr.base_ref_oid, &pr.base_ref_oid).await {
        Ok(()) => Ok(()),
        Err(_) if !pr.base_ref_name.is_empty() => {
            ensure_commit(repo, remote, &pr.base_ref_name, &pr.base_ref_oid).await
        }
        Err(e) => Err(e),
    }
}

/// Locates `gh` across `$PATH` and standard installer directories (a bundled desktop app on
/// macOS/Linux often inherits a minimal `PATH` without Homebrew, `~/.local/bin`, or mise shims).
fn find_gh() -> PathBuf {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = xade_core::proc::home_dir() {
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".local/share/mise/shims"));
        #[cfg(windows)]
        dirs.push(home.join("scoop/shims"));
    }
    #[cfg(not(windows))]
    {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from("/home/linuxbrew/.linuxbrew/bin"));
        dirs.push(PathBuf::from("/usr/bin"));
    }
    #[cfg(windows)]
    {
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            dirs.push(PathBuf::from(pf).join("GitHub CLI"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("Programs/GitHub CLI"));
        }
    }
    xade_core::proc::find_program(&dirs, "gh").unwrap_or_else(|| PathBuf::from("gh"))
}

async fn pr_source(repo: &Repo, pr_ref: &str) -> Result<Source, BlastError> {
    let pr_ref = safe_arg(pr_ref)?;
    let mut cmd = Command::new(find_gh());
    cmd.args([
        "pr",
        "view",
        pr_ref,
        "--json",
        "baseRefName,baseRefOid,headRefOid,headRepository,headRepositoryOwner,number,title,url",
    ])
    .current_dir(&repo.top)
    .env("GH_PROMPT_DISABLED", "1")
    .env("GH_NO_UPDATE_NOTIFIER", "1")
    .env("NO_COLOR", "1")
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true);
    xade_core::proc::LeadGroup::no_window(&mut cmd);
    let out = run(cmd, SLOW_TIMEOUT, BlastError::GhMissing).await?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
        if err.contains("gh auth login")
            || err.contains("not logged in")
            || err.contains("authentication")
            || err.contains("gh_token")
        {
            return Err(BlastError::GhUnauthenticated);
        }
        return Err(fail(&out));
    }
    let pr: PrView =
        serde_json::from_slice(&out.stdout).map_err(|e| BlastError::Failed(format!("gh: {e}")))?;
    if !is_sha(&pr.base_ref_oid) || !is_sha(&pr.head_ref_oid) {
        return Err(BlastError::Failed(
            crate::i18n::t().workspace.git_base_failed.into(),
        ));
    }
    let head_slug = match (&pr.head_repository, &pr.head_repository_owner) {
        (Some(r), Some(o)) => Some(format!("{}/{}", o.login, r.name).to_ascii_lowercase()),
        _ => None,
    };
    let known = remotes(repo).await;
    let find = |slug: &str| {
        known
            .iter()
            .find(|(_, s)| s == slug)
            .map(|(n, _)| n.as_str())
    };
    let base_remote = slug_of_pr_url(&pr.url).as_deref().and_then(find);
    let head_remote = head_slug.as_deref().and_then(find);
    let number = pr.number.to_string();
    match (head_remote, base_remote) {
        (Some(head), base) => {
            ensure_commit(repo, head, &pr.head_ref_oid, &pr.head_ref_oid).await?;
            ensure_base(repo, base.unwrap_or(head), &pr).await?;
        }
        // A fork (or a deleted one) is no remote here: the base repo still serves the PR's head.
        (None, Some(base)) => {
            let pull = format!("pull/{number}/head");
            ensure_commit(repo, base, &pull, &pr.head_ref_oid).await?;
            ensure_base(repo, base, &pr).await?;
        }
        (None, None) => return Err(BlastError::PrNotLocal),
    }
    let label = format!("#{} {}", pr.number, pr.title.trim());
    commits_source(repo, &pr.base_ref_oid, &pr.head_ref_oid, label).await
}

// ---- Building the graph -------------------------------------------------------------------------

struct Analyzed {
    path: String,
    diff: DiffData,
    changed: Vec<ChangedSymbol>,
    /// The new text, kept for the languages whose symbols are extracted.
    new_text: Option<String>,
}

/// The CPU part: diffs and changed symbols of every file.
fn analyze_files(top: &Path, files: Vec<FileInput>) -> (Vec<Analyzed>, usize) {
    let mut noise = 0;
    let mut out = Vec::new();
    for f in files {
        let diff = DiffData::from_texts(&top.join(&f.path), &f.old, &f.new);
        if diff.too_large {
            noise += 1;
            continue;
        }
        // A rename or mode change without an edit says nothing about the code.
        if diff.added + diff.removed == 0 {
            continue;
        }
        let changed = symbols::changed_symbols(&f.path, &f.old, &f.new, &diff);
        let keep = symbols::lang_of(&f.path) != symbols::Lang::Other;
        out.push(Analyzed {
            new_text: keep.then_some(f.new),
            path: f.path,
            diff,
            changed,
        });
    }
    (out, noise)
}

/// A changed symbol the search looks for.
struct Target {
    id: NodeId,
    name: String,
    start: usize,
    end: usize,
    deleted: bool,
    added: bool,
    /// A changed signature or a deletion: its references are kept before the others'.
    risky: bool,
}

async fn build_graph(repo: &Repo, src: Source) -> BlastGraph {
    let Source {
        label,
        files,
        noise,
        new_side,
        base,
        is_turn,
    } = src;
    let top = repo.top.clone();
    let (analyzed, extra_noise) =
        match tokio::task::spawn_blocking(move || analyze_files(&top, files)).await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(error = %e, "blast radius file analysis failed");
                (Vec::new(), 0)
            }
        };
    let mut nodes: BTreeMap<NodeId, SymbolNode> = BTreeMap::new();
    let mut file_diffs = BTreeMap::new();
    let mut targets = Vec::new();
    let mut test_modified = BTreeSet::new();
    let mut changed_texts: BTreeMap<String, String> = BTreeMap::new();
    for a in analyzed {
        for cs in &a.changed {
            let id = NodeId {
                path: a.path.clone(),
                symbol: cs.symbol.qualified.clone(),
                start_line: cs.symbol.start,
            };
            if cs.is_test {
                test_modified.insert(id.clone());
            }
            if !cs.file_level && !cs.is_test {
                targets.push(Target {
                    id: id.clone(),
                    name: cs.symbol.name.clone(),
                    start: cs.symbol.start,
                    end: cs.symbol.end,
                    deleted: cs.change == ChangeKind::Deleted,
                    added: cs.change == ChangeKind::Added,
                    risky: matches!(cs.change, ChangeKind::Signature | ChangeKind::Deleted),
                });
            }
            nodes.insert(
                id.clone(),
                SymbolNode {
                    id,
                    role: NodeRole::Modified,
                    change: Some(cs.change),
                    end_line: cs.symbol.end,
                    added: cs.added,
                    removed: cs.removed,
                    is_test: cs.is_test,
                    confidence: None,
                    snippet: None,
                },
            );
        }
        if let Some(t) = a.new_text {
            changed_texts.insert(a.path.clone(), t);
        }
        file_diffs.insert(a.path, a.diff);
    }
    let searchable = searchable_targets(targets, &nodes);
    let (ref_nodes, edges) = if repo.git && !searchable.is_empty() {
        let changed_paths: BTreeSet<&str> = file_diffs.keys().map(String::as_str).collect();
        find_references(
            repo,
            &new_side,
            base.as_deref(),
            &searchable,
            &changed_texts,
            &changed_paths,
            is_turn,
        )
        .await
    } else {
        (BTreeMap::new(), Vec::new())
    };
    for (id, n) in ref_nodes {
        nodes.entry(id).or_insert(n);
    }
    let verdict = verdict_of(
        &nodes,
        &edges,
        &file_diffs,
        &test_modified,
        noise + extra_noise,
    );
    BlastGraph {
        repo_root: repo.top.clone(),
        analyzed_dir: repo.cwd.clone(),
        source_label: label,
        auto_collapsed: verdict.modified_count > AUTO_COLLAPSE_ABOVE,
        nodes,
        edges,
        file_diffs,
        verdict,
    }
}

fn is_searchable(name: &str) -> bool {
    name.len() >= 2
        && !STOPLIST.contains(&name)
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// The targets worth searching for: not stoplisted, at most [`MAX_NAMES`] names, risky changes
/// (a new signature, a deletion) first.
fn searchable_targets(targets: Vec<Target>, nodes: &BTreeMap<NodeId, SymbolNode>) -> Vec<Target> {
    let mut rank: BTreeMap<&str, u8> = BTreeMap::new();
    for t in &targets {
        let risky = matches!(
            nodes.get(&t.id).and_then(|n| n.change),
            Some(ChangeKind::Signature | ChangeKind::Deleted)
        );
        let r = rank.entry(t.name.as_str()).or_insert(1);
        if risky {
            *r = 0;
        }
    }
    let mut order: Vec<(u8, &str)> = rank
        .iter()
        .filter(|(n, _)| is_searchable(n))
        .map(|(n, r)| (*r, *n))
        .collect();
    order.sort();
    let keep: BTreeSet<String> = order
        .into_iter()
        .take(MAX_NAMES)
        .map(|(_, n)| n.to_string())
        .collect();
    targets
        .into_iter()
        .filter(|t| keep.contains(&t.name))
        .collect()
}

// ---- Finding references -------------------------------------------------------------------------

/// One line `git grep` matched.
struct Hit {
    path: String,
    line: usize,
    text: String,
}

enum GrepIn<'a> {
    Worktree,
    Rev(&'a str),
}

/// `git grep` for whole-word `names`, a few per process.
async fn grep(repo: &Repo, at: GrepIn<'_>, names: &[String]) -> Vec<Hit> {
    let mut hits = Vec::new();
    for chunk in names.chunks(GREP_CHUNK) {
        let mut args: Vec<&str> = vec!["grep", "-n", "-w", "-F", "--null", "-I", "--no-color"];
        for n in chunk {
            args.extend(["-e", n]);
        }
        match at {
            GrepIn::Worktree => args.push("--untracked"),
            GrepIn::Rev(r) => args.push(r),
        }
        args.extend(["--", repo.pathspec()]);
        let mut cmd = git_cmd(&repo.top, &args);
        cmd.stderr(Stdio::null());
        let prefix = match at {
            GrepIn::Rev(r) => format!("{r}:"),
            GrepIn::Worktree => String::new(),
        };
        match run_capped(cmd).await {
            Ok((bytes, truncated)) => parse_hits(&bytes, &prefix, truncated, &mut hits),
            Err(e) => tracing::debug!(error = %e, "blast radius grep failed"),
        }
        if hits.len() >= MAX_HITS {
            break;
        }
    }
    hits
}

/// Runs `cmd`, keeping at most [`MAX_GREP_BYTES`] of stdout. `git grep` exits 1 when nothing matches.
async fn run_capped(mut cmd: Command) -> Result<(Vec<u8>, bool), BlastError> {
    let fut = async {
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                BlastError::GitMissing
            } else {
                BlastError::Failed(e.to_string())
            }
        })?;
        let Some(stdout) = child.stdout.take() else {
            return Err(BlastError::Failed(String::new()));
        };
        let mut buf = Vec::new();
        let mut reader = stdout.take(MAX_GREP_BYTES as u64 + 1);
        reader
            .read_to_end(&mut buf)
            .await
            .map_err(|e| BlastError::Failed(e.to_string()))?;
        let truncated = buf.len() > MAX_GREP_BYTES;
        if truncated {
            buf.truncate(MAX_GREP_BYTES);
            let _ = child.kill().await;
        }
        let _ = child.wait().await;
        Ok((buf, truncated))
    };
    timeout(SLOW_TIMEOUT, fut)
        .await
        .map_err(|_| BlastError::Failed(crate::i18n::t().workspace.git_timed_out.into()))?
}

/// Parses `path\0line\0text` records (the path prefixed by `<rev>:` when searching a commit).
fn parse_hits(bytes: &[u8], prefix: &str, truncated: bool, out: &mut Vec<Hit>) {
    let mut lines: Vec<&[u8]> = bytes.split(|&b| b == b'\n').collect();
    // The last record of a cut-off output may be partial.
    if truncated || lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    for rec in lines {
        let mut parts = rec.splitn(3, |&b| b == 0);
        let (Some(path), Some(line), Some(text)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let path = String::from_utf8_lossy(path);
        let path = path.strip_prefix(prefix).unwrap_or(&path).to_string();
        let Some(line) = std::str::from_utf8(line).ok().and_then(|l| l.parse().ok()) else {
            continue;
        };
        if is_noise_name(&path) {
            continue;
        }
        let text = String::from_utf8_lossy(text);
        let text: String = text.chars().take(MAX_LINE).collect();
        out.push(Hit { path, line, text });
    }
}

async fn find_references(
    repo: &Repo,
    new_side: &Side,
    base: Option<&str>,
    targets: &[Target],
    changed_texts: &BTreeMap<String, String>,
    changed_paths: &BTreeSet<&str>,
    is_turn: bool,
) -> (BTreeMap<NodeId, SymbolNode>, Vec<BlastEdge>) {
    let names: Vec<String> = targets
        .iter()
        .map(|t| t.name.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let deleted_names: Vec<String> = targets
        .iter()
        .filter(|t| t.deleted)
        .map(|t| t.name.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let new_in = match new_side {
        Side::Worktree => GrepIn::Worktree,
        Side::Rev(r) => GrepIn::Rev(r),
    };
    let base = base.filter(|b| *b != EMPTY_TREE && !deleted_names.is_empty());
    let (hits, base_hits) = tokio::join!(grep(repo, new_in, &names), async {
        match base {
            Some(b) => grep(repo, GrepIn::Rev(b), &deleted_names).await,
            None => Vec::new(),
        }
    });
    let file_syms = symbols_around(repo, new_side, &hits, changed_texts).await;
    link(
        targets,
        &hits,
        &base_hits,
        &file_syms,
        changed_paths,
        is_turn,
    )
}

/// The symbols of every file a reference was found in (the changed ones from memory, a few others
/// read), so each reference can name the function around it.
async fn symbols_around(
    repo: &Repo,
    new_side: &Side,
    hits: &[Hit],
    changed_texts: &BTreeMap<String, String>,
) -> BTreeMap<String, Vec<Symbol>> {
    let paths: BTreeSet<&str> = hits.iter().map(|h| h.path.as_str()).collect();
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut to_read: Vec<&str> = Vec::new();
    for p in paths {
        match changed_texts.get(p) {
            Some(t) => {
                texts.insert(p.to_string(), t.clone());
            }
            None if symbols::lang_of(p) != symbols::Lang::Other
                && to_read.len() < MAX_REF_FILES =>
            {
                to_read.push(p)
            }
            None => {}
        }
    }
    match new_side {
        Side::Worktree => {
            for p in to_read {
                if let Some(Ok(t)) = repo
                    .readable(p)
                    .map(|abs| read_worktree(&abs, Status::Modified))
                {
                    texts.insert(p.to_string(), t);
                }
            }
        }
        Side::Rev(rev) => {
            let items: Vec<(String, String)> = to_read
                .iter()
                .map(|p| (rev.clone(), p.to_string()))
                .collect();
            for (item, res) in items.iter().zip(show_many(&repo.top, &items).await) {
                if let Ok(t) = res {
                    texts.insert(item.1.clone(), t);
                }
            }
        }
    }
    tokio::task::spawn_blocking(move || {
        texts
            .into_iter()
            .map(|(p, t)| {
                let syms = symbols::extract(&p, &t);
                (p, syms)
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// Identifiers of `text` that are in `names`, with their byte offsets.
fn occurrences<'a>(text: &'a str, names: &BTreeSet<&str>) -> Vec<(&'a str, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    let is_id = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (start, is_id(c)) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                if names.contains(&text[s..i]) {
                    out.push((&text[s..i], s));
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn is_import_line(text: &str) -> bool {
    let t = text.trim_start();
    t.starts_with("use ")
        || t.starts_with("pub use ")
        || t.starts_with("pub(crate) use ")
        || t.starts_with("import ")
        || (t.starts_with("from ") && t.contains(" import "))
        || t.starts_with("export {")
        || t.starts_with("export *")
        || t.starts_with("#include")
        || t.contains("require(")
}

/// A comment, or a match inside a string, judged from the line alone.
fn is_low_line(text: &str, at: usize) -> bool {
    let t = text.trim_start();
    if t.starts_with("//")
        || t.starts_with("/*")
        || t.starts_with('*')
        || t.starts_with("--")
        || t == "#"
        || t.starts_with("# ")
        || t.starts_with("##")
        || t.starts_with("\"\"\"")
        || t.starts_with("'''")
    {
        return true;
    }
    let before = &text[..at];
    before.contains("//")
        || before.matches('"').count() % 2 == 1
        || before.matches('`').count() % 2 == 1
}

/// The name follows `::` or a receiver `.`.
fn is_qualified_use(text: &str, at: usize) -> bool {
    let before = &text[..at];
    before.ends_with("::") || (before.ends_with('.') && !before.ends_with(".."))
}

struct Occ<'a> {
    path: &'a str,
    line: usize,
    name: &'a str,
    text: &'a str,
    import: bool,
    low: bool,
    qualified: bool,
}

/// Turns grep hits into reference nodes and edges. `base_hits` are matches of the deleted names
/// in the base commit: a deleted symbol only has references in files that used it before.
fn link(
    targets: &[Target],
    hits: &[Hit],
    base_hits: &[Hit],
    file_syms: &BTreeMap<String, Vec<Symbol>>,
    changed_paths: &BTreeSet<&str>,
    is_turn: bool,
) -> (BTreeMap<NodeId, SymbolNode>, Vec<BlastEdge>) {
    let names: BTreeSet<&str> = targets.iter().map(|t| t.name.as_str()).collect();
    let mut by_name: BTreeMap<&str, Vec<&Target>> = BTreeMap::new();
    for t in targets {
        by_name.entry(t.name.as_str()).or_default().push(t);
    }
    let deleted_names: BTreeSet<&str> = targets
        .iter()
        .filter(|t| t.deleted)
        .map(|t| t.name.as_str())
        .collect();
    let used_before: BTreeSet<(&str, &str)> = base_hits
        .iter()
        .flat_map(|h| {
            occurrences(&h.text, &deleted_names)
                .into_iter()
                .map(|(n, _)| (n, h.path.as_str()))
        })
        .collect();
    let mut occs: Vec<Occ> = Vec::new();
    for h in hits {
        let import = is_import_line(&h.text);
        for (name, at) in occurrences(&h.text, &names) {
            occs.push(Occ {
                path: &h.path,
                line: h.line,
                name,
                text: &h.text,
                import,
                low: is_low_line(&h.text, at),
                qualified: is_qualified_use(&h.text, at),
            });
        }
    }
    let imported: BTreeSet<(&str, &str)> = occs
        .iter()
        .filter(|o| o.import)
        .map(|o| (o.path, o.name))
        .collect();
    let used: BTreeSet<(&str, &str)> = occs
        .iter()
        .filter(|o| !o.import)
        .map(|o| (o.path, o.name))
        .collect();
    let modified: BTreeSet<&NodeId> = targets
        .iter()
        .filter(|t| !t.deleted)
        .map(|t| &t.id)
        .collect();

    let mut per_target: BTreeMap<&NodeId, Vec<(BlastEdge, bool)>> = BTreeMap::new();
    let mut spans: BTreeMap<NodeId, usize> = BTreeMap::new();
    let mut tests: BTreeSet<NodeId> = BTreeSet::new();
    for o in &occs {
        // An import next to real uses only tells how sure the uses are.
        if o.import && used.contains(&(o.path, o.name)) {
            continue;
        }
        let confidence = if o.low {
            RefConfidence::Low
        } else if o.import || o.qualified || imported.contains(&(o.path, o.name)) {
            RefConfidence::Qualified
        } else {
            RefConfidence::NameOnly
        };
        let around = file_syms
            .get(o.path)
            .and_then(|syms| symbols::enclosing(syms, o.line));
        let from = match around {
            Some(s) => NodeId {
                path: o.path.to_string(),
                symbol: s.qualified.clone(),
                start_line: s.start,
            },
            None => {
                let f = symbols::file_symbol(o.path, o.line);
                NodeId {
                    path: o.path.to_string(),
                    symbol: f.qualified,
                    start_line: 1,
                }
            }
        };
        let is_mod = modified.contains(&from);
        if !is_mod {
            spans
                .entry(from.clone())
                .or_insert_with(|| around.map_or(o.line, |s| s.end));
            if symbols::is_test_path(o.path) || around.is_some_and(|s| s.is_test) {
                tests.insert(from.clone());
            }
        }
        for t in by_name.get(o.name).into_iter().flatten() {
            // A symbol added by this diff cannot be called by a file the diff did not touch.
            if t.added && !is_turn && !changed_paths.contains(o.path) {
                continue;
            }
            let own = !t.deleted && t.id.path == o.path && (t.start..=t.end).contains(&o.line);
            let unseen = t.deleted && !used_before.contains(&(o.name, o.path));
            if own || unseen || t.id == from {
                continue;
            }
            per_target.entry(&t.id).or_default().push((
                BlastEdge {
                    from: from.clone(),
                    to: t.id.clone(),
                    confidence,
                    call_line: Some(o.line),
                    call_snippet: Some(snippet(o.text)),
                },
                is_mod,
            ));
        }
    }

    let risky: BTreeSet<&NodeId> = targets.iter().filter(|t| t.risky).map(|t| &t.id).collect();
    // Risky targets first, so the total cap drops the quiet ones' references, not theirs.
    let mut per_target: Vec<_> = per_target.into_iter().collect();
    per_target.sort_by_key(|(id, _)| (!risky.contains(id), *id));
    let mut budget = MAX_REFS_TOTAL;
    let mut edges = Vec::new();
    for (_, mut list) in per_target {
        // Best first; one edge per caller; capped.
        list.sort_by(|a, b| {
            (std::cmp::Reverse(a.0.confidence), &a.0.from, a.0.call_line).cmp(&(
                std::cmp::Reverse(b.0.confidence),
                &b.0.from,
                b.0.call_line,
            ))
        });
        let mut seen = BTreeSet::new();
        for (e, is_mod) in list
            .into_iter()
            .filter(|(e, _)| seen.insert(e.from.clone()))
            .take(MAX_REFS_PER_SYMBOL)
        {
            // Calls between changed symbols are the graph's spine; only references are capped.
            if !is_mod {
                if budget == 0 {
                    continue;
                }
                budget -= 1;
            }
            edges.push(e);
        }
    }
    edges.sort();

    let mut nodes: BTreeMap<NodeId, SymbolNode> = BTreeMap::new();
    for e in &edges {
        if modified.contains(&e.from) {
            continue;
        }
        let role = if tests.contains(&e.from) {
            NodeRole::Test
        } else {
            NodeRole::Reference
        };
        let node = nodes.entry(e.from.clone()).or_insert_with(|| SymbolNode {
            id: e.from.clone(),
            role,
            change: None,
            end_line: spans.get(&e.from).copied().unwrap_or(e.from.start_line),
            added: 0,
            removed: 0,
            is_test: role == NodeRole::Test,
            confidence: None,
            snippet: None,
        });
        // Edges are sorted by line, so the first of the best confidence wins.
        if node.confidence.is_none_or(|c| e.confidence > c) {
            node.confidence = Some(e.confidence);
            node.snippet = e.call_snippet.clone();
        }
    }
    (nodes, edges)
}

fn snippet(text: &str) -> String {
    text.trim().chars().take(MAX_SNIPPET).collect()
}

fn verdict_of(
    nodes: &BTreeMap<NodeId, SymbolNode>,
    edges: &[BlastEdge],
    file_diffs: &BTreeMap<String, DiffData>,
    test_modified: &BTreeSet<NodeId>,
    noise: usize,
) -> Verdict {
    let is_test = |id: &NodeId| {
        nodes.get(id).is_some_and(|n| n.role == NodeRole::Test) || test_modified.contains(id)
    };
    let tested: BTreeSet<&NodeId> = edges
        .iter()
        .filter(|e| is_test(&e.from))
        .map(|e| &e.to)
        .collect();
    let mut v = Verdict {
        collapsed_noise_files: noise,
        total_diff_lines: file_diffs.values().map(|d| d.added + d.removed).sum(),
        ..Verdict::default()
    };
    let mut ref_files = BTreeSet::new();
    for n in nodes.values() {
        match n.role {
            NodeRole::Modified => {
                v.modified_count += 1;
                match n.change {
                    Some(ChangeKind::Signature) => v.signature_breaks += 1,
                    Some(ChangeKind::Deleted) => {
                        let live = edges.iter().filter(|e| e.to == n.id).count();
                        v.deleted_with_refs += usize::from(live > 0);
                        v.deleted_live_refs += live;
                    }
                    _ => {}
                }
                if n.change != Some(ChangeKind::Deleted)
                    && !test_modified.contains(&n.id)
                    && !tested.contains(&n.id)
                {
                    v.untested_count += 1;
                }
            }
            NodeRole::Reference => {
                v.reference_count += 1;
                ref_files.insert(n.id.path.as_str());
            }
            NodeRole::Test => {}
        }
    }
    v.reference_files = ref_files.len();
    v
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::path::Path;

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    const LIB_OLD: &str = "pub fn helper(a: u32) -> u32 {\n    a + 1\n}\n\npub fn removed_fn() -> u32 {\n    7\n}\n\npub fn untouched() {}\n";
    const LIB_NEW: &str = "pub fn helper(a: u32, b: u32) -> u32 {\n    a + b\n}\n\npub fn brand_new() {}\n\npub fn untouched() {}\n";
    const APP: &str =
        "use crate::lib::helper;\n\npub fn run() -> u32 {\n    helper(1, 2) + removed_fn()\n}\n";
    const TESTS: &str = "#[test]\nfn uses_helper() {\n    assert_eq!(helper(1, 2), 3);\n}\n";

    /// A repo on `main` with the old version committed.
    fn fixture() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        git(d, &["init", "-q"]);
        write(d, "src/lib.rs", LIB_OLD);
        write(d, "src/app.rs", APP);
        write(d, "tests/it.rs", TESTS);
        write(d, "Cargo.lock", "# one\n");
        git(d, &["add", "."]);
        git(d, &["commit", "-qm", "init"]);
        tmp
    }

    fn modified(g: &BlastGraph) -> Vec<(String, ChangeKind)> {
        g.nodes
            .values()
            .filter(|n| n.role == NodeRole::Modified)
            .map(|n| (n.id.symbol.clone(), n.change.unwrap()))
            .collect()
    }

    fn assert_helper_graph(g: &BlastGraph) {
        assert_eq!(
            modified(g),
            vec![
                ("brand_new".into(), ChangeKind::Added),
                ("helper".into(), ChangeKind::Signature),
                ("removed_fn".into(), ChangeKind::Deleted),
            ]
        );
        let refs: Vec<(&str, NodeRole)> = g
            .nodes
            .values()
            .filter(|n| n.role != NodeRole::Modified)
            .map(|n| (n.id.symbol.as_str(), n.role))
            .collect();
        assert_eq!(
            refs,
            vec![
                ("run", NodeRole::Reference),
                ("uses_helper", NodeRole::Test)
            ]
        );
        let edge = |from: &str, to: &str| {
            g.edges
                .iter()
                .find(|e| e.from.symbol == from && e.to.symbol == to)
        };
        // The import makes the use `Qualified`; the import line itself is no reference.
        let run_helper = edge("run", "helper").unwrap();
        assert_eq!(run_helper.confidence, RefConfidence::Qualified);
        assert_eq!(run_helper.call_line, Some(4));
        assert_eq!(
            run_helper.call_snippet.as_deref(),
            Some("helper(1, 2) + removed_fn()")
        );
        assert!(edge("uses_helper", "helper").is_some());
        // The deleted function is still called from `run`.
        let del = edge("run", "removed_fn").unwrap();
        assert_eq!(del.confidence, RefConfidence::NameOnly);
        assert!(edge("run", "brand_new").is_none());
        let v = &g.verdict;
        assert_eq!(
            (
                v.modified_count,
                v.signature_breaks,
                v.deleted_with_refs,
                v.deleted_live_refs,
                v.reference_count,
                v.reference_files,
            ),
            (3, 1, 1, 1, 1, 1)
        );
        // `brand_new` has no test; `helper` has one.
        assert_eq!(v.untested_count, 1);
        assert!(!g.auto_collapsed);
        assert!(g.file_diffs.contains_key("src/lib.rs"));
        // Same input, same output.
        assert!(g.edges.windows(2).all(|w| w[0] <= w[1]));
    }

    #[tokio::test]
    async fn analyzes_the_working_tree_with_untracked_and_noise() {
        let tmp = fixture();
        let d = tmp.path();
        write(d, "src/lib.rs", LIB_NEW);
        write(d, "Cargo.lock", "# two\n");
        write(d, "src/fresh.rs", "pub fn fresh_one() {}\n");
        write(d, "logo.png", "not really a png");
        let g = analyze(d, CompareSpec::WorkingTree).await.unwrap();
        let mut m = modified(&g);
        // The untracked file's symbol is `Added`; the lock file and the image are noise.
        assert!(m.contains(&("fresh_one".into(), ChangeKind::Added)));
        m.retain(|(n, _)| n != "fresh_one");
        assert_eq!(m.len(), 3);
        assert_eq!(g.verdict.collapsed_noise_files, 2);
        assert_eq!(g.verdict.modified_count, 4);
        assert_eq!(g.verdict.untested_count, 2);
        assert_eq!(g.repo_root, std::fs::canonicalize(d).unwrap());
        // Drop the extras to compare the shared part of the graph.
        std::fs::remove_file(d.join("src/fresh.rs")).unwrap();
        std::fs::remove_file(d.join("logo.png")).unwrap();
        let g = analyze(d, CompareSpec::WorkingTree).await.unwrap();
        assert_helper_graph(&g);
        assert_eq!(g.verdict.collapsed_noise_files, 1);
    }

    #[tokio::test]
    async fn analyzes_two_refs_against_their_merge_base() {
        let tmp = fixture();
        let d = tmp.path();
        git(d, &["checkout", "-q", "-b", "feature"]);
        write(d, "src/lib.rs", LIB_NEW);
        git(d, &["commit", "-qam", "change"]);
        // `main` moves on: its own changes are not part of the comparison.
        git(d, &["checkout", "-q", "main"]);
        write(d, "other.rs", "pub fn elsewhere() {}\n");
        git(d, &["add", "."]);
        git(d, &["commit", "-qm", "main moves"]);
        let g = analyze(
            d,
            CompareSpec::Refs {
                base: "main".into(),
                head: "feature".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(g.source_label, "main..feature");
        assert_helper_graph(&g);
        let branches = list_branches(d, false).await.unwrap();
        assert_eq!(branches.branches, ["feature", "main"]);
        assert_eq!(branches.default_base.as_deref(), Some("main"));
        assert_eq!(branches.current.as_deref(), Some("main"));
        let bad = analyze(
            d,
            CompareSpec::Refs {
                base: "--output=x".into(),
                head: "feature".into(),
            },
        )
        .await;
        assert!(matches!(bad, Err(BlastError::Failed(_))));
    }

    #[tokio::test]
    async fn analyzes_a_turn_held_in_memory() {
        let tmp = fixture();
        let d = tmp.path();
        write(d, "src/lib.rs", LIB_NEW);
        let g = analyze(
            d,
            CompareSpec::Turn {
                files: vec![TurnFileInput {
                    rel_path: "./src/lib.rs".into(),
                    old_text: LIB_OLD.into(),
                    new_text: LIB_NEW.into(),
                }],
            },
        )
        .await
        .unwrap();
        assert_helper_graph(&g);
        assert_eq!(g.verdict.collapsed_noise_files, 0);
    }

    #[tokio::test]
    async fn a_turn_in_a_folder_without_a_repo_has_no_references() {
        let tmp = tempfile::tempdir().unwrap();
        let g = analyze(
            tmp.path(),
            CompareSpec::Turn {
                files: vec![TurnFileInput {
                    rel_path: "a.rs".into(),
                    old_text: "fn a() {}\n".into(),
                    new_text: "fn a() { 1; }\n".into(),
                }],
            },
        )
        .await
        .unwrap();
        assert_eq!(modified(&g), vec![("a".into(), ChangeKind::Body)]);
        assert!(g.edges.is_empty());
        assert_eq!(
            analyze(tmp.path(), CompareSpec::WorkingTree)
                .await
                .unwrap_err(),
            BlastError::NotARepo
        );
    }

    #[tokio::test]
    async fn an_unborn_repo_diffs_against_the_empty_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        git(d, &["init", "-q"]);
        write(d, "a.rs", "pub fn first() {}\n");
        write(d, "b.rs", "pub fn second() { first(); }\n");
        git(d, &["add", "a.rs"]);
        let g = analyze(d, CompareSpec::WorkingTree).await.unwrap();
        assert_eq!(
            modified(&g),
            vec![
                ("first".into(), ChangeKind::Added),
                ("second".into(), ChangeKind::Added),
            ]
        );
        // `second` is a changed symbol calling another one.
        let e = &g.edges[0];
        assert_eq!(
            (e.from.symbol.as_str(), e.to.symbol.as_str()),
            ("second", "first")
        );
        assert_eq!(g.nodes[&e.from].role, NodeRole::Modified);
    }

    #[tokio::test]
    async fn deleting_a_symbol_finds_the_callers_that_still_use_it() {
        let tmp = fixture();
        let d = tmp.path();
        // `run` is updated in the same change, so nothing is left to break.
        write(d, "src/lib.rs", LIB_NEW);
        write(
            d,
            "src/app.rs",
            "use crate::lib::helper;\n\npub fn run() -> u32 {\n    helper(1, 2)\n}\n",
        );
        let g = analyze(d, CompareSpec::WorkingTree).await.unwrap();
        assert_eq!(g.verdict.deleted_with_refs, 0);
        assert_eq!(g.verdict.deleted_live_refs, 0);
        assert!(g.edges.iter().all(|e| e.to.symbol != "removed_fn"));
    }

    #[tokio::test]
    async fn too_many_changed_symbols_collapse_the_layout() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        git(d, &["init", "-q"]);
        let body: String = (0..25).map(|i| format!("pub fn f{i}() {{}}\n")).collect();
        write(d, "many.rs", &body);
        let g = analyze(d, CompareSpec::WorkingTree).await.unwrap();
        assert_eq!(g.verdict.modified_count, 25);
        assert!(g.auto_collapsed);
    }

    #[test]
    fn noise_files_are_recognized_by_name() {
        for p in [
            "Cargo.lock",
            "web/package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
            "dist/app.min.js",
            "a.min.css",
            "src/api.generated.ts",
            "img/logo.png",
            "clip.mp4",
        ] {
            assert!(is_noise_name(p), "{p}");
        }
        for p in ["src/lib.rs", "locker.rs", "src/generated_at.rs", "a.js"] {
            assert!(!is_noise_name(p), "{p}");
        }
    }

    fn target(path: &str, name: &str, start: usize, end: usize, deleted: bool) -> Target {
        Target {
            id: NodeId {
                path: path.into(),
                symbol: name.into(),
                start_line: start,
            },
            name: name.into(),
            start,
            end,
            deleted,
            added: false,
            risky: deleted,
        }
    }

    fn hit(path: &str, line: usize, text: &str) -> Hit {
        Hit {
            path: path.into(),
            line,
            text: text.into(),
        }
    }

    #[test]
    fn the_stoplist_keeps_common_names_out_of_the_search() {
        let nodes = BTreeMap::new();
        let kept = searchable_targets(
            vec![
                target("a.rs", "new", 1, 2, false),
                target("a.rs", "len", 3, 4, false),
                target("a.rs", "x", 5, 6, false),
                target("a.rs", "compute_total", 7, 8, false),
            ],
            &nodes,
        );
        let names: Vec<&str> = kept.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["compute_total"]);
    }

    #[test]
    fn classifies_how_sure_each_reference_is() {
        let targets = [target("lib.rs", "compute", 1, 3, false)];
        let hits = [
            hit("lib.rs", 2, "    compute(1) // own body"),
            hit("a.rs", 1, "use crate::lib::compute;"),
            hit("a.rs", 5, "    compute(2)"),
            hit("b.rs", 3, "    lib::compute(2)"),
            hit("c.rs", 4, "    x.compute(2)"),
            hit("d.rs", 6, "    compute(2)"),
            hit("e.rs", 7, "    // call compute(2) here"),
            hit("f.rs", 8, "    let s = \"compute\";"),
            hit("g.rs", 9, "use crate::lib::compute;"),
        ];
        let (nodes, edges) = link(
            &targets,
            &hits,
            &[],
            &BTreeMap::new(),
            &BTreeSet::new(),
            false,
        );
        let got: Vec<(&str, RefConfidence)> = edges
            .iter()
            .map(|e| (e.from.path.as_str(), e.confidence))
            .collect();
        assert_eq!(
            got,
            vec![
                // The use next to the import is sure; the import line itself is dropped.
                ("a.rs", RefConfidence::Qualified),
                ("b.rs", RefConfidence::Qualified),
                ("c.rs", RefConfidence::Qualified),
                ("d.rs", RefConfidence::NameOnly),
                ("e.rs", RefConfidence::Low),
                ("f.rs", RefConfidence::Low),
                // An import alone (a re-export) is still a reference.
                ("g.rs", RefConfidence::Qualified),
            ]
        );
        // Without a known symbol around them, references group under their file.
        assert!(nodes
            .keys()
            .all(|id| id.start_line == 1 && id.symbol == id.path));
        // The own definition range is excluded.
        assert!(edges.iter().all(|e| e.from.path != "lib.rs"));
    }

    #[test]
    fn references_name_the_function_around_them_and_flag_tests() {
        let targets = [target("lib.rs", "compute", 1, 3, false)];
        let hits = [
            hit("a.rs", 12, "    compute(1)"),
            hit("a.rs", 30, "    compute(2)"),
            hit("tests/t.rs", 5, "    compute(3)"),
        ];
        let mk = |q: &str, start, end, test| Symbol {
            name: q.into(),
            qualified: q.into(),
            start,
            sig_end: start,
            end,
            header: String::new(),
            is_test: test,
        };
        let syms = BTreeMap::from([
            (
                "a.rs".to_string(),
                vec![mk("caller", 10, 15, false), mk("later", 28, 32, false)],
            ),
            ("tests/t.rs".to_string(), vec![mk("checks", 3, 8, false)]),
        ]);
        let (nodes, edges) = link(&targets, &hits, &[], &syms, &BTreeSet::new(), false);
        assert_eq!(edges.len(), 3);
        let roles: Vec<(&str, NodeRole, usize)> = nodes
            .values()
            .map(|n| (n.id.symbol.as_str(), n.role, n.end_line))
            .collect();
        assert_eq!(
            roles,
            vec![
                ("caller", NodeRole::Reference, 15),
                ("later", NodeRole::Reference, 32),
                ("checks", NodeRole::Test, 8),
            ]
        );
        assert_eq!(
            nodes.values().next().unwrap().snippet.as_deref(),
            Some("compute(1)")
        );
    }

    #[test]
    fn each_symbol_keeps_at_most_fifty_references() {
        let targets = [target("lib.rs", "compute", 1, 3, false)];
        let hits: Vec<Hit> = (0..80)
            .map(|i| hit(&format!("f{i:03}.rs"), 1, "compute(1)"))
            .collect();
        let (nodes, edges) = link(
            &targets,
            &hits,
            &[],
            &BTreeMap::new(),
            &BTreeSet::new(),
            false,
        );
        assert_eq!((edges.len(), nodes.len()), (50, 50));
    }

    #[test]
    fn the_total_reference_cap_keeps_risky_symbols_references_first() {
        // The quiet target sorts first by path; the risky one still keeps all its references.
        let quiet = target("a.rs", "quiet_fn", 1, 3, false);
        let mut risky = target("z.rs", "risky_fn", 1, 3, false);
        risky.risky = true;
        let hits: Vec<Hit> = (0..50)
            .flat_map(|i| {
                [
                    hit(&format!("q{i:03}.rs"), 1, "quiet_fn(1)"),
                    hit(&format!("r{i:03}.rs"), 1, "risky_fn(1)"),
                ]
            })
            .collect();
        let (_, edges) = link(
            &[quiet, risky],
            &hits,
            &[],
            &BTreeMap::new(),
            &BTreeSet::new(),
            false,
        );
        let to = |p: &str| edges.iter().filter(|e| e.to.path == p).count();
        assert_eq!(edges.len(), MAX_REFS_TOTAL);
        assert_eq!((to("z.rs"), to("a.rs")), (50, MAX_REFS_TOTAL - 50));
    }

    #[tokio::test]
    async fn an_oversized_change_keeps_the_first_files_and_counts_the_rest_as_noise() {
        let tmp = fixture();
        let d = tmp.path();
        for i in 0..MAX_FILES + 10 {
            write(
                d,
                &format!("m/f{i:03}.rs"),
                &format!("pub fn a{i}() {{}}\n"),
            );
        }
        git(d, &["add", "-A"]);
        git(d, &["commit", "-q", "-m", "many"]);
        for i in 0..MAX_FILES + 10 {
            write(
                d,
                &format!("m/f{i:03}.rs"),
                &format!("pub fn a{i}() {{ 1; }}\n"),
            );
        }
        let g = analyze(d, CompareSpec::WorkingTree).await.unwrap();
        assert_eq!(g.verdict.collapsed_noise_files, 10);
        let files: BTreeSet<&str> = g
            .nodes
            .values()
            .filter(|n| n.role == NodeRole::Modified && n.id.path.starts_with("m/"))
            .map(|n| n.id.path.as_str())
            .collect();
        assert_eq!(files.len(), MAX_FILES);
    }

    #[test]
    fn a_deleted_symbol_only_counts_callers_that_used_it_before() {
        let targets = [target("lib.rs", "gone", 1, 3, true)];
        let now = [hit("a.rs", 4, "gone()"), hit("new.rs", 1, "gone()")];
        let before = [hit("a.rs", 4, "gone()")];
        let (_, edges) = link(
            &targets,
            &now,
            &before,
            &BTreeMap::new(),
            &BTreeSet::new(),
            false,
        );
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].from.path, "a.rs");
    }

    #[test]
    fn parses_grep_records_for_a_worktree_and_a_commit() {
        let out =
            b"src/a.rs\x001\x00fn foo() {}\nCargo.lock\x002\x00foo\nsrc/b.rs\x0010\x00  foo(1)\n";
        let mut hits = Vec::new();
        parse_hits(out, "", false, &mut hits);
        let got: Vec<(&str, usize)> = hits.iter().map(|h| (h.path.as_str(), h.line)).collect();
        assert_eq!(got, [("src/a.rs", 1), ("src/b.rs", 10)]);
        let mut hits = Vec::new();
        parse_hits(
            b"abc123:src/a.rs\x003\x00foo\npartial",
            "abc123:",
            true,
            &mut hits,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(
            (hits[0].path.as_str(), hits[0].text.as_str()),
            ("src/a.rs", "foo")
        );
    }

    #[test]
    fn matches_pr_repositories_to_local_remotes() {
        for (url, slug) in [
            ("git@github.com:Acme/Widgets.git", "acme/widgets"),
            ("https://github.com/acme/widgets", "acme/widgets"),
            ("ssh://git@github.com/acme/widgets.git/", "acme/widgets"),
        ] {
            assert_eq!(slug_of_url(url).as_deref(), Some(slug), "{url}");
        }
        assert_eq!(
            slug_of_pr_url("https://github.com/acme/widgets/pull/12").as_deref(),
            Some("acme/widgets")
        );
        assert!(is_sha(&"a".repeat(40)));
        assert!(!is_sha("--upload-pack=x"));
        let json = br#"{"baseRefOid":"b","headRefOid":"h","headRepository":{"id":"x","name":"widgets"},"headRepositoryOwner":{"id":"y","login":"Fork"},"number":7,"title":"Fix","url":"https://github.com/acme/widgets/pull/7"}"#;
        let pr: PrView = serde_json::from_slice(json).unwrap();
        assert_eq!(
            (pr.number, pr.head_repository.unwrap().name),
            (7, "widgets".into())
        );
    }

    #[tokio::test]
    async fn a_modified_test_helper_does_not_match_production_names() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        git(d, &["init", "-q"]);
        write(
            d,
            "src/inbox.ts",
            "export function loadInbox() {\n  return 1;\n}\n",
        );
        write(
            d,
            "src/InboxPage.test.tsx",
            "import { loadInbox } from \"./inbox\";\n\nfunction render() {\n  loadInbox();\n}\n",
        );
        write(
            d,
            "src/queue.ts",
            "export function drain(queue: Queue) {\n  queue.flush();\n}\n",
        );
        git(d, &["add", "."]);
        git(d, &["commit", "-qm", "init"]);
        write(
            d,
            "src/inbox.ts",
            "export function loadInbox() {\n  return 2;\n}\n",
        );
        write(
            d,
            "src/InboxPage.test.tsx",
            "import { loadInbox } from \"./inbox\";\n\nfunction flush() {\n  return 0;\n}\n\nfunction render() {\n  loadInbox();\n}\n",
        );
        let g = analyze(d, CompareSpec::WorkingTree).await.unwrap();
        let helper = g
            .nodes
            .values()
            .find(|n| n.role == NodeRole::Modified && n.id.symbol == "flush")
            .unwrap();
        assert!(helper.is_test);
        // No search runs for a test-file symbol: `queue.flush()` in an untouched file is no ref.
        assert!(g
            .edges
            .iter()
            .all(|e| !(e.from.path == "src/queue.ts" && e.to.symbol == "flush")));
        assert!(g
            .edges
            .iter()
            .all(|e| e.to.path != "src/InboxPage.test.tsx"));
        // The test still references the changed production symbol.
        assert!(g.edges.iter().any(|e| {
            e.from.path == "src/InboxPage.test.tsx"
                && e.to.path == "src/inbox.ts"
                && e.to.symbol == "loadInbox"
        }));
    }

    #[tokio::test]
    async fn an_added_symbol_ignores_untouched_files_but_matches_changed_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        git(d, &["init", "-q"]);
        write(d, "src/lib.rs", "pub fn existing() {}\n");
        write(
            d,
            "src/other.rs",
            "pub fn legacy() {\n    fresh_handler();\n}\n",
        );
        write(d, "src/app.rs", "pub fn run() {}\n");
        git(d, &["add", "."]);
        git(d, &["commit", "-qm", "init"]);
        write(
            d,
            "src/lib.rs",
            "pub fn existing() {}\n\npub fn fresh_handler() {}\n",
        );
        write(d, "src/app.rs", "pub fn run() {\n    fresh_handler();\n}\n");
        let g = analyze(d, CompareSpec::WorkingTree).await.unwrap();
        assert!(g
            .edges
            .iter()
            .any(|e| e.from.path == "src/app.rs" && e.to.symbol == "fresh_handler"));
        assert!(g
            .edges
            .iter()
            .all(|e| !(e.from.path == "src/other.rs" && e.to.symbol == "fresh_handler")));
    }

    #[tokio::test]
    async fn detects_the_default_branch_and_fetches_remote_refs() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "--bare", "-q"]);
        let remote_str = remote.to_str().unwrap();
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q"]);
        write(&work, "src/lib.rs", "pub fn base() {}\n");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-qm", "base"]);
        git(&work, &["remote", "add", "origin", remote_str]);
        git(&work, &["push", "-q", "-u", "origin", "main"]);
        git(&work, &["checkout", "-qb", "qa"]);
        write(&work, "src/lib.rs", "pub fn base() { 1; }\n");
        git(&work, &["commit", "-qam", "qa change"]);
        git(&work, &["push", "-q", "-u", "origin", "qa"]);
        git(&remote, &["symbolic-ref", "HEAD", "refs/heads/qa"]);
        let list = list_branches(&work, true).await.unwrap();
        assert_eq!(list.default_base.as_deref(), Some("origin/qa"));
        assert_eq!(list.current.as_deref(), Some("qa"));
        assert!(list.branches.contains(&"qa".to_string()));
        assert!(list.branches.contains(&"origin/qa".to_string()));
        let cached = list_branches(&work, false).await.unwrap();
        assert_eq!(cached.default_base.as_deref(), Some("origin/qa"));

        // A client without a local `qa` fetches it from the bare remote.
        git(root, &["clone", "-q", remote_str, "client"]);
        let client = root.join("client");
        git(&client, &["checkout", "-qb", "main", "origin/main"]);
        git(&client, &["branch", "-D", "qa"]);
        git(&client, &["update-ref", "-d", "refs/remotes/origin/qa"]);
        let g = analyze(
            &client,
            CompareSpec::Refs {
                base: "main".into(),
                head: "qa".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(g.source_label, "main..qa");
        assert!(g.nodes.values().any(|n| n.id.symbol == "base"));

        // An updated remote branch is fetched again when named with its remote.
        write(
            &work,
            "src/lib.rs",
            "pub fn base() { 1; }\n\npub fn second() {}\n",
        );
        git(&work, &["commit", "-qam", "qa update"]);
        git(&work, &["push", "-q", "origin", "qa"]);
        let g = analyze(
            &client,
            CompareSpec::Refs {
                base: "main".into(),
                head: "origin/qa".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(g.source_label, "main..origin/qa");
        assert!(g.nodes.values().any(|n| n.id.symbol == "second"));
    }

    #[tokio::test]
    async fn a_pr_of_an_unknown_repo_is_not_local() {
        let tmp = fixture();
        let repo = open_repo(tmp.path()).await.unwrap();
        git(
            tmp.path(),
            &["remote", "add", "origin", "git@github.com:acme/widgets.git"],
        );
        let known = remotes(&repo).await;
        assert_eq!(
            known,
            vec![("origin".to_string(), "acme/widgets".to_string())]
        );
        assert!(matches!(
            analyze(tmp.path(), CompareSpec::GitHubPr("--web".into())).await,
            Err(BlastError::Failed(_))
        ));
    }
}
