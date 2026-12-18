//! Where the changed files come from: git (a working tree, two refs) and `gh` (a PR). Every file
//! that changed is listed cheaply (name-status joined with numstat, no blob is read) and none is
//! left out; its diff is loaded later, one file at a time. Every git and `gh` call is async and
//! killed when the run is dropped, so a superseded run leaves no process behind.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::time::timeout;

use super::model::{
    BranchList, ChangeStatus, CompareSpec, HiddenFile, PrState, Review, ReviewError, ReviewFile,
};
use super::risk;
use crate::workspace::diff::model::DiffData;
use crate::workspace::git::changes::{
    git_cmd, git_line, git_output, is_media, parse_diff_name_status, read_rev, read_worktree,
    ChangedFile, ListError, Scope, Status,
};
use crate::workspace::scope;

/// The tree of a repo with no commit yet.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// `git diff`, `gh` and `git fetch` may take this long; plain git calls use `git_output`'s own limit.
const SLOW_TIMEOUT: Duration = Duration::from_secs(15);
/// A fetch may move real data over a slow link.
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);
/// Safety ceiling: the first changed files (by path) are listed, the rest are reported as hidden.
const MAX_CHANGED: usize = 2000;
/// Appended to a diff cut at its cap.
const TRUNCATED: &str = "\n[... truncated]";

fn list_err(e: ListError) -> ReviewError {
    match e {
        ListError::GitMissing => ReviewError::GitMissing,
        ListError::NotARepo => ReviewError::NotARepo,
        ListError::Failed(m) => ReviewError::Failed(m),
    }
}

// ---- Public entry points ------------------------------------------------------------------------

/// Runs `spec` over the repo holding `cwd`. Files are looked at only inside `cwd`.
pub async fn review(cwd: &Path, spec: CompareSpec) -> Result<Review, ReviewError> {
    let repo = open_repo(cwd).await?;
    let source = match spec {
        CompareSpec::WorkingTree => working_tree_source(&repo).await?,
        CompareSpec::Refs { base, head } => refs_source(&repo, &base, &head).await?,
        CompareSpec::GitHubPr(pr) => pr_source(&repo, &pr).await?,
    };
    build_review(repo, source).await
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
    match run(cmd, FETCH_TIMEOUT, ReviewError::GitMissing).await {
        Ok(out) if !out.status.success() => {
            tracing::debug!(error = %fail(&out), "changes review git call failed");
        }
        Err(e) => tracing::debug!(error = %e, "changes review git call failed"),
        Ok(_) => {}
    }
}

/// Local and remote branch names, sorted, with the default base and current branch when known.
pub async fn list_branches(cwd: &Path, fetch: bool) -> Result<BranchList, ReviewError> {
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
    let refs = refs.map_err(list_err)?;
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

fn fail(out: &Output) -> ReviewError {
    let line = String::from_utf8_lossy(&out.stderr)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string);
    ReviewError::Failed(line.unwrap_or_else(|| crate::i18n::t().workspace.git_base_failed.into()))
}

/// Kills a child's whole process group when dropped, unless disarmed. `kill_on_drop` alone reaches
/// only the child itself, so a fetch abandoned mid-way would leave its transport (`ssh`,
/// `git-remote-https`) running.
struct GroupGuard(Option<u32>);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            xade_core::proc::kill_group(pid, true);
        }
    }
}

/// Runs `cmd` to completion, `missing` when its program does not exist. The child leads a process
/// group of its own, killed whole when the call is dropped (a run replaced or aborted) or times out.
async fn run(
    mut cmd: Command,
    limit: Duration,
    missing: ReviewError,
) -> Result<Output, ReviewError> {
    xade_core::proc::LeadGroup::lead_group(&mut cmd);
    let child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            missing
        } else {
            ReviewError::Failed(e.to_string())
        }
    })?;
    let mut guard = GroupGuard(child.id());
    match timeout(limit, child.wait_with_output()).await {
        Ok(Ok(out)) => {
            // Finished and reaped: its pid may be reused, so there is nothing left to kill.
            guard.0 = None;
            Ok(out)
        }
        Ok(Err(e)) => Err(ReviewError::Failed(e.to_string())),
        Err(_) => Err(ReviewError::Failed(
            crate::i18n::t().workspace.git_timed_out.into(),
        )),
    }
}

/// Runs `cmd`, keeping at most `cap` bytes of stdout (the process is killed past that). The flag
/// says the output was cut. A non-zero exit is not an error here.
async fn run_capped(mut cmd: Command, cap: usize) -> Result<(Vec<u8>, bool), ReviewError> {
    let fut = async {
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ReviewError::GitMissing
            } else {
                ReviewError::Failed(e.to_string())
            }
        })?;
        let Some(stdout) = child.stdout.take() else {
            return Err(ReviewError::Failed(String::new()));
        };
        let mut buf = Vec::new();
        let mut reader = stdout.take(cap as u64 + 1);
        reader
            .read_to_end(&mut buf)
            .await
            .map_err(|e| ReviewError::Failed(e.to_string()))?;
        let truncated = buf.len() > cap;
        if truncated {
            buf.truncate(cap);
            let _ = child.kill().await;
        }
        let _ = child.wait().await;
        Ok((buf, truncated))
    };
    timeout(SLOW_TIMEOUT, fut)
        .await
        .map_err(|_| ReviewError::Failed(crate::i18n::t().workspace.git_timed_out.into()))?
}

/// A ref or id typed by the user must not read as an option.
fn safe_arg(s: &str) -> Result<&str, ReviewError> {
    if s.is_empty() || s.starts_with('-') || s.contains(['\0', '\n']) {
        return Err(ReviewError::Failed(
            crate::i18n::t().workspace.git_base_failed.into(),
        ));
    }
    Ok(s)
}

#[derive(Clone, Debug, Default)]
struct Repo {
    /// The repo root; paths in the review are relative to it.
    top: PathBuf,
    /// The analyzed folder, the only place files are read from.
    cwd: PathBuf,
    /// `cwd` relative to `top`, `/`-terminated; empty at the root.
    prefix: String,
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

async fn open_repo(cwd: &Path) -> Result<Repo, ReviewError> {
    let out = git_output(cwd, &["rev-parse", "--show-toplevel", "--show-prefix"])
        .await
        .map_err(list_err)?;
    if !out.status.success() {
        return Err(ReviewError::NotARepo);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.split('\n');
    let top = lines.next().unwrap_or_default().trim_end_matches('\r');
    if top.is_empty() {
        return Err(ReviewError::NotARepo);
    }
    let prefix = lines.next().unwrap_or_default().trim_end_matches('\r');
    Ok(Repo {
        top: PathBuf::from(top),
        cwd: cwd.to_path_buf(),
        prefix: prefix.to_string(),
    })
}

// ---- What changed -------------------------------------------------------------------------------

/// Where the new text lives.
#[derive(Clone, Debug, Default)]
enum NewSide {
    #[default]
    Worktree,
    Rev(String),
}

/// `(added, removed)` per path; `None` for a binary file.
type Counts = BTreeMap<String, Option<(usize, usize)>>;

/// What is known of one file, to load its diff later.
#[derive(Clone, Debug)]
struct FileMeta {
    from: Option<String>,
    status: Status,
}

struct Source {
    label: String,
    /// A PR's description and comments, see `Review::context`.
    context: String,
    pr_body: String,
    pr_state: Option<PrState>,
    pr_url: String,
    pr_head: String,
    pr_approved: Option<bool>,
    old_rev: String,
    new_side: NewSide,
    /// Tracked changes (name-status), in git's order.
    changed: Vec<ChangedFile>,
    counts: Counts,
    /// Untracked files of the working tree (repo-relative).
    untracked: Vec<String>,
}

pub(super) fn is_noise_name(path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    file.ends_with(".lock")
        || matches!(file.as_str(), "package-lock.json" | "pnpm-lock.yaml")
        || file.ends_with(".min.js")
        || file.ends_with(".min.css")
        || file.contains(".generated.")
        || is_media(Path::new(path))
}

/// Parses `git diff --numstat -z -M`: `<added>\t<removed>\t<path>\0`, or
/// `<added>\t<removed>\t\0<old>\0<new>\0` for a rename; `-\t-` counts mark a binary file.
fn parse_numstat(out: &str) -> Counts {
    let mut map = Counts::new();
    let mut parts = out.split('\0');
    while let Some(rec) = parts.next() {
        if rec.is_empty() {
            continue;
        }
        let mut fields = rec.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let counts = added.parse().ok().zip(removed.parse().ok());
        let path = if path.is_empty() {
            let _old = parts.next();
            match parts.next() {
                Some(new) => new,
                None => break,
            }
        } else {
            path
        };
        map.insert(path.trim_end_matches('/').to_string(), counts);
    }
    map
}

/// The tracked changes between `revs` (one rev: that rev against the working tree) with their
/// line counts. Nothing is read but git's own diff stats.
async fn tracked_changes(
    repo: &Repo,
    revs: &[&str],
) -> Result<(Vec<ChangedFile>, Counts), ReviewError> {
    let list = |mode: &'static str| {
        let mut args = vec!["diff", mode, "-z", "-M"];
        args.extend_from_slice(revs);
        args.extend(["--", repo.pathspec()]);
        run(
            git_cmd(&repo.top, &args),
            SLOW_TIMEOUT,
            ReviewError::GitMissing,
        )
    };
    let (names, stats) = tokio::join!(list("--name-status"), list("--numstat"));
    let (names, stats) = (names?, stats?);
    if !names.status.success() {
        return Err(fail(&names));
    }
    if !stats.status.success() {
        return Err(fail(&stats));
    }
    Ok((
        parse_diff_name_status(&String::from_utf8_lossy(&names.stdout)),
        parse_numstat(&String::from_utf8_lossy(&stats.stdout)),
    ))
}

async fn working_tree_source(repo: &Repo) -> Result<Source, ReviewError> {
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
    let (tracked, others) = tokio::join!(
        tracked_changes(repo, &revs),
        git_output(&repo.top, &ls_args),
    );
    let (changed, counts) = tracked?;
    let others = others.map_err(list_err)?;
    let untracked: Vec<String> = String::from_utf8_lossy(&others.stdout)
        .split('\0')
        .map(|p| p.trim_end_matches('/'))
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    Ok(Source {
        label: String::new(),
        context: String::new(),
        pr_body: String::new(),
        pr_state: None,
        pr_url: String::new(),
        pr_head: String::new(),
        pr_approved: None,
        old_rev: base.to_string(),
        new_side: NewSide::Worktree,
        changed,
        counts,
        untracked,
    })
}

/// `merge-base(base, head)` against `head`, both commits already local.
async fn commits_source(
    repo: &Repo,
    base: &str,
    head: &str,
    label: String,
) -> Result<Source, ReviewError> {
    let out = run(
        git_cmd(&repo.top, &["merge-base", base, head]),
        SLOW_TIMEOUT,
        ReviewError::GitMissing,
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
        .ok_or_else(|| ReviewError::Failed(crate::i18n::t().workspace.git_base_failed.into()))?;
    // The head is read again for every diff the user opens: pin it to the commit the map was built
    // from, so a branch that moves meanwhile cannot make a diff disagree with its counts.
    let head = git_line(
        &repo.top,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{head}^{{commit}}"),
        ],
    )
    .await
    .unwrap_or_else(|| head.to_string());
    let (changed, counts) = tracked_changes(repo, &[&merge_base, &head]).await?;
    Ok(Source {
        label,
        context: String::new(),
        pr_body: String::new(),
        pr_state: None,
        pr_url: String::new(),
        pr_head: String::new(),
        pr_approved: None,
        old_rev: merge_base,
        new_side: NewSide::Rev(head),
        changed,
        counts,
        untracked: Vec::new(),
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

async fn refs_source(repo: &Repo, base: &str, head: &str) -> Result<Source, ReviewError> {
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
    #[serde(default)]
    state: String,
    #[serde(rename = "isDraft", default)]
    is_draft: bool,
}

/// `gh`'s `state` of a PR (`OPEN`, `CLOSED`, `MERGED`) and its draft flag; `None` for a state
/// this does not know.
fn pr_state_of(state: &str, draft: bool) -> Option<PrState> {
    match state {
        "MERGED" => Some(PrState::Merged),
        "CLOSED" => Some(PrState::Closed),
        "OPEN" if draft => Some(PrState::Draft),
        "OPEN" => Some(PrState::Open),
        _ => None,
    }
}

/// A field gh sends as `null` (or leaves out) is the type's default.
fn or_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// What else people and the forge say about a PR; fetched apart from `PrView`, so that a failure
/// here costs the review its context and never the review itself.
#[derive(Deserialize, Default)]
struct PrExtras {
    author: Option<PrOwner>,
    #[serde(rename = "isDraft", default)]
    is_draft: bool,
    #[serde(rename = "reviewDecision", default, deserialize_with = "or_default")]
    review_decision: String,
    #[serde(default, deserialize_with = "or_default")]
    body: String,
    #[serde(default, deserialize_with = "or_default")]
    labels: Vec<PrLabel>,
    #[serde(default, deserialize_with = "or_default")]
    comments: Vec<PrComment>,
    #[serde(default, deserialize_with = "or_default")]
    reviews: Vec<PrReview>,
    #[serde(default, deserialize_with = "or_default")]
    commits: Vec<PrCommit>,
    #[serde(rename = "statusCheckRollup", default, deserialize_with = "or_default")]
    checks: Vec<PrCheck>,
}

#[derive(Deserialize)]
struct PrLabel {
    name: String,
}

#[derive(Deserialize)]
struct PrComment {
    author: Option<PrOwner>,
    #[serde(default, deserialize_with = "or_default")]
    body: String,
    #[serde(default, deserialize_with = "or_default")]
    url: String,
}

#[derive(Deserialize)]
struct PrReview {
    author: Option<PrOwner>,
    #[serde(default, deserialize_with = "or_default")]
    state: String,
    #[serde(default, deserialize_with = "or_default")]
    body: String,
}

#[derive(Deserialize)]
struct PrCommit {
    #[serde(rename = "messageHeadline", default, deserialize_with = "or_default")]
    headline: String,
}

/// A check run (`name`, `conclusion`) or a commit status (`context`, `state`).
#[derive(Deserialize)]
struct PrCheck {
    #[serde(default, deserialize_with = "or_default")]
    name: String,
    #[serde(default, deserialize_with = "or_default")]
    context: String,
    #[serde(default, deserialize_with = "or_default")]
    conclusion: String,
    #[serde(default, deserialize_with = "or_default")]
    state: String,
}

/// A comment on a line of the PR's diff (the REST API's shape).
#[derive(Deserialize)]
struct InlineComment {
    user: Option<PrOwner>,
    #[serde(default, deserialize_with = "or_default")]
    path: String,
    line: Option<u64>,
    #[serde(default, deserialize_with = "or_default")]
    body: String,
    #[serde(default, deserialize_with = "or_default")]
    html_url: String,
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
async fn ensure_commit(
    repo: &Repo,
    remote: &str,
    what: &str,
    sha: &str,
) -> Result<(), ReviewError> {
    if has_commit(repo, sha).await {
        return Ok(());
    }
    let cmd = git_noninteractive(
        &repo.top,
        &["fetch", "--no-tags", "--no-write-fetch-head", remote, what],
    );
    let out = run(cmd, FETCH_TIMEOUT, ReviewError::GitMissing).await?;
    if !out.status.success() {
        return Err(fail(&out));
    }
    // A ref moves on: only the commit the PR showed is what the review is about.
    if has_commit(repo, sha).await {
        Ok(())
    } else {
        Err(ReviewError::PrNotLocal)
    }
}

/// Fetches the PR's base commit, falling back to its base branch name when the commit id is gone.
async fn ensure_base(repo: &Repo, remote: &str, pr: &PrView) -> Result<(), ReviewError> {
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

/// Why a failed `gh` call failed: not signed in, or what it said.
fn gh_failure(out: &Output) -> ReviewError {
    let err = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
    if err.contains("gh auth login")
        || err.contains("not logged in")
        || err.contains("authentication")
        || err.contains("gh_token")
    {
        return ReviewError::GhUnauthenticated;
    }
    fail(out)
}

/// Sends the signed-in `gh` account's approval to the PR at `url`. The one call here that writes
/// to GitHub: only the host's confirmed action reaches it.
pub async fn approve_pr(dir: &Path, url: &str) -> Result<(), ReviewError> {
    let url = safe_arg(url)?;
    let cmd = gh_command(dir, &["pr", "review", url, "--approve"]);
    // A review is written to GitHub: give it the time a fetch gets, and when even that is not
    // enough say so, since the approval may have gone through.
    let out = match run(cmd, FETCH_TIMEOUT, ReviewError::GhMissing).await {
        Err(ReviewError::Failed(why)) if why == crate::i18n::t().workspace.git_timed_out => {
            return Err(ReviewError::Failed(
                crate::i18n::t().windows.pr_approve_timeout.into(),
            ));
        }
        other => other?,
    };
    if out.status.success() {
        Ok(())
    } else {
        Err(gh_failure(&out))
    }
}

/// A comment on one line of a PR's diff, as the user wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineComment {
    /// The PR's page.
    pub url: String,
    /// The commit at the PR's head, which the line belongs to.
    pub head: String,
    /// Repo-relative path, and the line of its new version.
    pub path: String,
    pub line: usize,
    pub body: String,
}

/// Posts `c` as a review comment on the new side of the PR's diff, from the signed-in `gh`
/// account. The other call here that writes to GitHub: only the host's confirmed action reaches it.
pub async fn post_line_comment(dir: &Path, c: &LineComment) -> Result<(), ReviewError> {
    let url = safe_arg(&c.url)?;
    let (Some((host, pull)), true) = (
        pr_endpoint(url),
        is_sha(&c.head)
            && c.line > 0
            && !c.path.is_empty()
            && !c.path.contains('\0')
            && !c.body.trim().is_empty(),
    ) else {
        return Err(ReviewError::Failed(
            crate::i18n::t().workspace.git_base_failed.into(),
        ));
    };
    let endpoint = format!("{pull}/comments");
    // `-f` sends a value as the text it is, whatever it looks like; only `line` is a number.
    let (body, commit, path, line) = (
        format!("body={}", c.body),
        format!("commit_id={}", c.head),
        format!("path={}", c.path),
        format!("line={}", c.line),
    );
    let cmd = gh_command(
        dir,
        &[
            "api",
            "--hostname",
            host,
            "-X",
            "POST",
            &endpoint,
            "-f",
            &body,
            "-f",
            &commit,
            "-f",
            &path,
            "-F",
            &line,
            "-f",
            "side=RIGHT",
        ],
    );
    // Like an approval: when even a fetch's time is not enough say so, the comment may be there.
    let out = match run(cmd, FETCH_TIMEOUT, ReviewError::GhMissing).await {
        Err(ReviewError::Failed(why)) if why == crate::i18n::t().workspace.git_timed_out => {
            return Err(ReviewError::Failed(
                crate::i18n::t().windows.pr_comment_timeout.into(),
            ));
        }
        other => other?,
    };
    if out.status.success() {
        return Ok(());
    }
    match api_error_text(&String::from_utf8_lossy(&out.stdout)) {
        Some(why) if !matches!(gh_failure(&out), ReviewError::GhUnauthenticated) => {
            Err(ReviewError::Failed(why))
        }
        _ => Err(gh_failure(&out)),
    }
}

/// What GitHub said when it refused a `gh api` call: its `message` and the first of its `errors`
/// ("Unprocessable Entity: line must be part of the diff"); `None` when the answer is no such JSON.
fn api_error_text(stdout: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let message = v.get("message")?.as_str()?.trim();
    let detail = v.get("errors").and_then(|e| e.as_array()).and_then(|e| {
        e.iter().find_map(|x| {
            x.as_str()
                .or_else(|| x.get("message").and_then(|m| m.as_str()))
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
    });
    Some(match detail {
        Some(d) => format!("{message}: {d}"),
        None => message.to_string(),
    })
}

/// A `gh` call in `dir` that never asks anything, with its output piped.
fn gh_command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(find_gh());
    cmd.args(args)
        .current_dir(dir)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    xade_core::proc::LeadGroup::no_window(&mut cmd);
    cmd
}

async fn pr_source(repo: &Repo, pr_ref: &str) -> Result<Source, ReviewError> {
    let pr_ref = safe_arg(pr_ref)?;
    let cmd = gh_command(
        &repo.top,
        &[
            "pr",
            "view",
            pr_ref,
            "--json",
            "baseRefName,baseRefOid,headRefOid,headRepository,headRepositoryOwner,number,title,url,state,isDraft",
        ],
    );
    let out = run(cmd, SLOW_TIMEOUT, ReviewError::GhMissing).await?;
    if !out.status.success() {
        return Err(gh_failure(&out));
    }
    let pr: PrView =
        serde_json::from_slice(&out.stdout).map_err(|e| ReviewError::Failed(format!("gh: {e}")))?;
    if !is_sha(&pr.base_ref_oid) || !is_sha(&pr.head_ref_oid) {
        return Err(ReviewError::Failed(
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
        (None, None) => return Err(ReviewError::PrNotLocal),
    }
    let label = format!("#{} {}", pr.number, pr.title.trim());
    let mut source = commits_source(repo, &pr.base_ref_oid, &pr.head_ref_oid, label).await?;
    source.pr_state = pr_state_of(&pr.state, pr.is_draft);
    source.pr_url = pr.url.clone();
    source.pr_head = pr.head_ref_oid.clone();
    let page = pr_page_of(repo, &pr).await;
    source.context = page.context;
    source.pr_body = page.body;
    source.pr_approved = page.approved;
    Ok(source)
}

/// What the PR's page says besides its diff: the text for the model, the description to show, and
/// whether the signed-in account already approves the PR. Best effort, empty and unknown when `gh`
/// cannot say (the review does not depend on it).
struct PrPage {
    context: String,
    body: String,
    approved: Option<bool>,
}

async fn pr_page_of(repo: &Repo, pr: &PrView) -> PrPage {
    let url = pr.url.as_str();
    let view = [
        "pr",
        "view",
        url,
        "--json",
        "author,isDraft,reviewDecision,body,labels,comments,reviews,commits,statusCheckRollup",
    ];
    let (extras, inline, me) = tokio::join!(
        gh_json::<PrExtras>(&repo.top, &view),
        inline_comments(&repo.top, url),
        signed_in_login(&repo.top, url),
    );
    let approved = match (&extras, &me) {
        (Some(x), Some(me)) => Some(approves(&x.reviews, me)),
        _ => None,
    };
    let extras = extras.unwrap_or_default();
    PrPage {
        context: pr_context(&extras, &inline),
        body: shown_body(&extras.body),
        approved,
    }
}

/// The most of a description the window shows.
const BODY_MAX: usize = 20_000;

/// A description for display: line ends made `\n`, the HTML comments of a PR template (which a
/// reader never sees on GitHub) dropped, blank edges trimmed, and cut to `BODY_MAX` characters.
fn shown_body(body: &str) -> String {
    let mut text = body.replace("\r\n", "\n").replace('\r', "\n");
    while let Some(start) = text.find("<!--") {
        match text[start..].find("-->") {
            Some(len) => text.replace_range(start..start + len + 3, ""),
            None => {
                text.truncate(start);
                break;
            }
        }
    }
    let text = text.trim();
    match text.char_indices().nth(BODY_MAX) {
        Some((cut, _)) => format!("{}…", text[..cut].trim_end()),
        None => text.to_string(),
    }
}

/// The host of a PR page link (`https://host/o/r/pull/1`).
fn host_of(pr_url: &str) -> Option<&str> {
    pr_url
        .split("://")
        .nth(1)?
        .split('/')
        .next()
        .filter(|h| !h.is_empty())
}

/// The login of the account `gh` is signed in with on the PR's host.
async fn signed_in_login(dir: &Path, pr_url: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Me {
        login: String,
    }
    let host = host_of(pr_url)?;
    let me: Me = gh_json(dir, &["api", "--hostname", host, "user"]).await?;
    Some(me.login).filter(|l| !l.is_empty())
}

/// Whether `login`'s latest verdict among the PR's reviews is an approval: a comment does not
/// undo it, a change request or a dismissal does.
fn approves(reviews: &[PrReview], login: &str) -> bool {
    reviews
        .iter()
        .rfind(|r| {
            r.author
                .as_ref()
                .is_some_and(|a| a.login.eq_ignore_ascii_case(login))
                && matches!(
                    r.state.as_str(),
                    "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED"
                )
        })
        .is_some_and(|r| r.state == "APPROVED")
}

/// Runs `gh` and reads its JSON output; `None` on any failure, which is only logged.
async fn gh_json<T: serde::de::DeserializeOwned>(dir: &Path, args: &[&str]) -> Option<T> {
    let out = match run(gh_command(dir, args), SLOW_TIMEOUT, ReviewError::GhMissing).await {
        Ok(out) if out.status.success() => out,
        Ok(out) => {
            tracing::debug!(error = %fail(&out), "changes review gh call failed");
            return None;
        }
        Err(e) => {
            tracing::debug!(error = %e, "changes review gh call failed");
            return None;
        }
    };
    serde_json::from_slice(&out.stdout)
        .map_err(|e| tracing::debug!(error = %e, "changes review gh output unreadable"))
        .ok()
}

/// The comments left on lines of the PR's diff (the first page, 100 of them at most).
async fn inline_comments(dir: &Path, pr_url: &str) -> Vec<InlineComment> {
    let Some((host, pull)) = pr_endpoint(pr_url) else {
        return Vec::new();
    };
    let path = format!("{pull}/comments?per_page=100");
    gh_json(dir, &["api", "--hostname", host, &path])
        .await
        .unwrap_or_default()
}

/// A PR page link (`https://host/owner/repo/pull/7`) as `gh api` wants it: the host, and the PR's
/// REST path (`repos/owner/repo/pulls/7`).
fn pr_endpoint(pr_url: &str) -> Option<(&str, String)> {
    let (repo_url, rest) = pr_url.rsplit_once("/pull/")?;
    let number: u64 = rest.split(['/', '?', '#']).next()?.parse().ok()?;
    let mut parts = repo_url.rsplit('/');
    let (name, owner) = (parts.next()?, parts.next()?);
    if name.is_empty() || owner.is_empty() {
        return None;
    }
    Some((
        host_of(pr_url)?,
        format!("repos/{owner}/{name}/pulls/{number}"),
    ))
}

/// What a prompt carries of a PR's page. Each piece is cut short, and the whole is cut at
/// `CONTEXT_MAX`.
const PR_BODY_MAX: usize = 4_000;
const PR_COMMENTS: usize = 10;
const PR_REVIEWS: usize = 15;
const PR_INLINE: usize = 15;
const PR_COMMITS: usize = 30;
const PR_CHECKS_LISTED: usize = 8;
const PR_COMMENT_MAX: usize = 600;
const CONTEXT_MAX: usize = 12_000;

fn cut_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn one_line_cut(s: &str, max: usize) -> String {
    cut_chars(&s.split_whitespace().collect::<Vec<_>>().join(" "), max)
}

/// The last `max` of `lines` under `title`, as a block (empty when there are none).
fn block(title: &str, lines: &[String], max: usize) -> String {
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "{title}\n{}\n",
        lines[lines.len().saturating_sub(max)..].join("\n")
    )
}

/// A PR's page as plain text for a prompt: who and where it stands, the description, the commits,
/// the checks, the reviews and approvals, the comments and the ones on lines of the diff, each with
/// its link so the model can point at it. Empty when there is nothing.
fn pr_context(x: &PrExtras, inline: &[InlineComment]) -> String {
    let who = |o: &Option<PrOwner>| {
        o.as_ref()
            .map_or("someone", |a| a.login.as_str())
            .to_string()
    };
    let mut parts: Vec<String> = Vec::new();

    let mut status = Vec::new();
    if let Some(a) = &x.author {
        status.push(format!("author @{}", a.login));
    }
    if x.is_draft {
        status.push("draft".to_string());
    }
    if !x.review_decision.is_empty() {
        status.push(format!("review decision {}", x.review_decision));
    }
    if !x.labels.is_empty() {
        let names: Vec<&str> = x.labels.iter().map(|l| l.name.as_str()).collect();
        status.push(format!("labels {}", names.join(", ")));
    }
    if !status.is_empty() {
        parts.push(format!("{}\n", status.join("; ")));
    }
    let body = x.body.trim();
    if !body.is_empty() {
        parts.push(format!("Description:\n{}\n", cut_chars(body, PR_BODY_MAX)));
    }
    let commits: Vec<String> = x
        .commits
        .iter()
        .filter(|c| !c.headline.trim().is_empty())
        .map(|c| format!("- {}", one_line_cut(&c.headline, 160)))
        .collect();
    parts.push(block("Commits, oldest first:", &commits, PR_COMMITS));
    let failing: Vec<String> = x
        .checks
        .iter()
        .filter(|c| {
            matches!(
                c.conclusion.as_str(),
                "FAILURE" | "TIMED_OUT" | "CANCELLED" | "STARTUP_FAILURE" | "ACTION_REQUIRED"
            ) || matches!(c.state.as_str(), "FAILURE" | "ERROR")
        })
        .map(|c| {
            let name = if c.name.is_empty() {
                &c.context
            } else {
                &c.name
            };
            format!("- {} failed", one_line_cut(name, 100))
        })
        .collect();
    if !x.checks.is_empty() {
        let line = format!(
            "Checks: {} in all, {} failing.\n{}",
            x.checks.len(),
            failing.len(),
            failing[..failing.len().min(PR_CHECKS_LISTED)]
                .iter()
                .map(|l| format!("{l}\n"))
                .collect::<String>()
        );
        parts.push(line);
    }
    let reviews: Vec<String> = x
        .reviews
        .iter()
        .filter(|r| !r.state.is_empty() && r.state != "PENDING")
        .map(|r| {
            let text = one_line_cut(&r.body, PR_COMMENT_MAX);
            let sep = if text.is_empty() { "" } else { ": " };
            format!("- @{} {}{sep}{text}", who(&r.author), r.state)
        })
        .collect();
    parts.push(block("Reviews, oldest first:", &reviews, PR_REVIEWS));
    let comments: Vec<String> = x
        .comments
        .iter()
        .filter(|c| !c.body.trim().is_empty())
        .map(|c| {
            let link = if c.url.is_empty() {
                String::new()
            } else {
                format!(" ({})", c.url)
            };
            format!(
                "- @{}{link}: {}",
                who(&c.author),
                one_line_cut(&c.body, PR_COMMENT_MAX)
            )
        })
        .collect();
    parts.push(block("Comments, oldest first:", &comments, PR_COMMENTS));
    let on_lines: Vec<String> = inline
        .iter()
        .filter(|c| !c.body.trim().is_empty())
        .map(|c| {
            let at = c.line.map(|l| format!(":{l}")).unwrap_or_default();
            let link = if c.html_url.is_empty() {
                String::new()
            } else {
                format!(" ({})", c.html_url)
            };
            format!(
                "- @{} on {}{at}{link}: {}",
                who(&c.user),
                one_line_cut(&c.path, 120),
                one_line_cut(&c.body, PR_COMMENT_MAX)
            )
        })
        .collect();
    parts.push(block(
        "Comments on lines of the diff, oldest first:",
        &on_lines,
        PR_INLINE,
    ));

    let out: String = parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    cut_chars(&out, CONTEXT_MAX)
}

// ---- Building the review ------------------------------------------------------------------------

fn status_of(s: Status) -> ChangeStatus {
    match s {
        Status::Added | Status::Untracked => ChangeStatus::Added,
        Status::Deleted => ChangeStatus::Deleted,
        Status::Renamed => ChangeStatus::Renamed,
        Status::Modified | Status::Conflict => ChangeStatus::Modified,
    }
}

/// Lines of an untracked file, which counts as all added; `None` when it may not be read, is too
/// big, binary or a nested repo.
fn count_untracked(repo: &Repo, rel: &str) -> Option<usize> {
    let abs = repo.readable(rel)?;
    let text = read_worktree(&abs, Status::Untracked).ok()?;
    Some(text.lines().count())
}

struct Classified {
    files: Vec<ReviewFile>,
    hidden: Vec<HiddenFile>,
    meta: BTreeMap<String, FileMeta>,
}

/// Splits the changed files into the map's files and the hidden ones (noise, binary, over the
/// ceiling). Reads the untracked files to count their lines, so it runs off the async threads.
fn classify(
    repo: &Repo,
    entries: Vec<ChangedFile>,
    overflow: Vec<ChangedFile>,
    counts: &Counts,
) -> Classified {
    let mut out = Classified {
        files: Vec::new(),
        hidden: Vec::new(),
        meta: BTreeMap::new(),
    };
    for f in overflow {
        let (added, removed) = counts.get(&f.rel).copied().flatten().unwrap_or((0, 0));
        out.hidden.push(HiddenFile {
            path: f.rel,
            added,
            removed,
        });
    }
    for f in entries {
        let lines = if is_noise_name(&f.rel) {
            None
        } else if f.status == Status::Untracked {
            count_untracked(repo, &f.rel).map(|n| (n, 0))
        } else {
            // Missing from numstat: nothing to count (a mode change, say).
            counts.get(&f.rel).copied().unwrap_or(Some((0, 0)))
        };
        match lines {
            Some((added, removed)) => {
                out.meta.insert(
                    f.rel.clone(),
                    FileMeta {
                        from: f.from.clone(),
                        status: f.status,
                    },
                );
                out.files.push(ReviewFile {
                    role: risk::role_of(&f.rel),
                    path: f.rel,
                    from: f.from,
                    status: status_of(f.status),
                    added,
                    removed,
                    risk: Default::default(),
                    reasons: Vec::new(),
                });
            }
            None => {
                // Noise keeps the counts git knows; binary and unreadable files have none.
                let (added, removed) = counts.get(&f.rel).copied().flatten().unwrap_or((0, 0));
                out.hidden.push(HiddenFile {
                    path: f.rel,
                    added,
                    removed,
                });
            }
        }
    }
    out
}

async fn build_review(repo: Repo, src: Source) -> Result<Review, ReviewError> {
    let Source {
        label,
        context,
        pr_body,
        pr_state,
        pr_url,
        pr_head,
        pr_approved,
        old_rev,
        new_side,
        changed,
        counts,
        untracked,
    } = src;
    let mut entries = changed;
    entries.extend(untracked.into_iter().map(|rel| ChangedFile {
        rel,
        status: Status::Untracked,
        from: None,
        scope: Scope::Uncommitted,
        base_override: None,
    }));
    // Stable, so a path git lists as changed wins over the same path listed as untracked (a file
    // removed from the index but kept on disk is both); then each path appears once.
    entries.sort_by(|a, b| a.rel.cmp(&b.rel));
    entries.dedup_by(|later, first| later.rel == first.rel);
    // Noise and binary files are hidden whatever their number: they never use the budget a real
    // source file needs.
    let (quiet, mut entries): (Vec<ChangedFile>, Vec<ChangedFile>) = entries
        .into_iter()
        .partition(|f| is_noise_name(&f.rel) || matches!(counts.get(&f.rel), Some(None)));
    let overflow = entries.split_off(entries.len().min(MAX_CHANGED));
    entries.extend(quiet);
    let worker = repo.clone();
    let Classified {
        mut files,
        mut hidden,
        meta,
    } = tokio::task::spawn_blocking(move || classify(&worker, entries, overflow, &counts))
        .await
        .map_err(|e| ReviewError::Failed(e.to_string()))?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    hidden.sort_by(|a, b| a.path.cmp(&b.path));
    // The map shows what is hidden as a count and a short list; past this the rest adds nothing.
    hidden.truncate(MAX_CHANGED);
    risk::assess_all(&mut files);
    Ok(Review {
        repo_root: repo.top.clone(),
        analyzed_dir: repo.cwd.clone(),
        source_label: label,
        pr_state,
        pr_url,
        pr_head,
        pr_approved,
        context,
        pr_body,
        files,
        hidden,
        diffs: DiffSource {
            repo,
            old_rev,
            new_side,
            meta: Arc::new(meta),
        },
    })
}

// ---- Loading a diff -----------------------------------------------------------------------------

/// Loads a file's diff or its unified text later, off the UI thread.
#[derive(Clone, Debug, Default)]
pub struct DiffSource {
    repo: Repo,
    /// What the old side is read from: `HEAD`, the empty tree of an unborn repo or a merge-base.
    old_rev: String,
    new_side: NewSide,
    meta: Arc<BTreeMap<String, FileMeta>>,
}

impl DiffSource {
    fn meta_of(&self, path: &str) -> FileMeta {
        self.meta.get(path).cloned().unwrap_or(FileMeta {
            from: None,
            status: Status::Modified,
        })
    }

    /// The side-by-side diff of one file (repo-relative path), for the viewer.
    pub async fn load_diff(&self, path: &str) -> Result<DiffData, String> {
        let binary = || crate::i18n::t().workspace.git_diff_binary.to_string();
        if is_media(Path::new(path)) {
            return Err(binary());
        }
        let FileMeta { from, status } = self.meta_of(path);
        let abs = self.repo.top.join(path);
        let old = match status {
            Status::Added | Status::Untracked => String::new(),
            _ => {
                read_rev(
                    &self.repo.top,
                    &self.old_rev,
                    from.as_deref().unwrap_or(path),
                )
                .await?
            }
        };
        match &self.new_side {
            NewSide::Worktree => {
                let target = self.repo.readable(path).ok_or_else(binary)?;
                tokio::task::spawn_blocking(move || {
                    let new = read_worktree(&target, status)?;
                    Ok(DiffData::from_texts(&abs, &old, &new))
                })
                .await
                .map_err(|_| crate::i18n::t().workspace.git_diff_cancelled.to_string())?
            }
            NewSide::Rev(rev) => {
                let new = match status {
                    Status::Deleted => String::new(),
                    _ => read_rev(&self.repo.top, rev, path).await?,
                };
                tokio::task::spawn_blocking(move || DiffData::from_texts(&abs, &old, &new))
                    .await
                    .map_err(|_| crate::i18n::t().workspace.git_diff_cancelled.to_string())
            }
        }
    }

    /// Unified diff text per file, in the order given, each cut at `per_file_cap` bytes and all
    /// together at `total_cap`, for a prompt. A file with no text to show (unreadable, empty
    /// diff) is left out; once the total is spent the rest is too.
    pub async fn unified(
        &self,
        paths: &[String],
        per_file_cap: usize,
        total_cap: usize,
    ) -> Vec<(String, String)> {
        let mut left = total_cap;
        let mut out = Vec::new();
        for path in paths {
            let cap = per_file_cap.min(left);
            if cap <= TRUNCATED.len() {
                break;
            }
            let meta = self.meta_of(path);
            let text = if meta.status == Status::Untracked {
                self.untracked_unified(path, cap)
            } else {
                self.tracked_unified(path, &meta, cap).await
            };
            if let Some(text) = text.filter(|t| !t.is_empty()) {
                left = left.saturating_sub(text.len());
                out.push((path.clone(), text));
            }
        }
        out
    }

    async fn tracked_unified(&self, path: &str, meta: &FileMeta, cap: usize) -> Option<String> {
        let mut args = vec![
            "--literal-pathspecs",
            "diff",
            "--no-color",
            "--no-ext-diff",
            "-M",
            self.old_rev.as_str(),
        ];
        if let NewSide::Rev(rev) = &self.new_side {
            args.push(rev);
        }
        args.push("--");
        // Both names, so git still sees the rename.
        args.extend(meta.from.as_deref());
        args.push(path);
        match run_capped(git_cmd(&self.repo.top, &args), cap).await {
            Ok((bytes, cut)) => Some(finish(&bytes, cut, cap)),
            Err(e) => {
                tracing::debug!(error = %e, "changes review diff failed");
                None
            }
        }
    }

    /// An untracked file has no `git diff`: show it as all added.
    fn untracked_unified(&self, path: &str, cap: usize) -> Option<String> {
        let abs = self.repo.readable(path)?;
        let text = read_worktree(&abs, Status::Untracked).ok()?;
        let n = text.lines().count();
        let mut diff = format!("diff --git a/{path} b/{path}\nnew file mode 100644\n");
        if n > 0 {
            diff.push_str(&format!("--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{n} @@\n"));
            for line in text.lines() {
                diff.push('+');
                diff.push_str(line);
                diff.push('\n');
            }
        }
        Some(truncate(diff, cap))
    }
}

/// Text from git's output, `cut` when the reader stopped at `cap`.
fn finish(bytes: &[u8], cut: bool, cap: usize) -> String {
    let mut text = String::from_utf8_lossy(bytes).into_owned();
    if cut {
        text.push_str(TRUNCATED);
    }
    truncate(text, cap)
}

/// Cuts `text` to at most `cap` bytes on a char boundary, marking the cut.
fn truncate(text: String, cap: usize) -> String {
    if text.len() <= cap {
        return text;
    }
    let mut keep = cap.saturating_sub(TRUNCATED.len());
    while !text.is_char_boundary(keep) {
        keep -= 1;
    }
    let mut cut = text;
    cut.truncate(keep);
    cut.push_str(TRUNCATED);
    cut
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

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

    const LIB_OLD: &str = "pub fn helper(a: u32) -> u32 {\n    a + 1\n}\n";
    const LIB_NEW: &str = "pub fn helper(a: u32, b: u32) -> u32 {\n    a + b\n}\n";

    /// A repo on `main` with the old version committed.
    fn fixture() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        git(d, &["init", "-q"]);
        write(d, "src/lib.rs", LIB_OLD);
        write(d, "src/app.rs", "pub fn run() {}\n");
        write(d, "Cargo.lock", "# one\n");
        git(d, &["add", "."]);
        git(d, &["commit", "-qm", "init"]);
        tmp
    }

    fn paths(r: &Review) -> Vec<&str> {
        r.files.iter().map(|f| f.path.as_str()).collect()
    }

    fn counts(r: &Review, path: &str) -> (usize, usize) {
        let f = r.file(path).unwrap();
        (f.added, f.removed)
    }

    #[tokio::test]
    async fn reviews_the_working_tree_with_untracked_and_noise() {
        let tmp = fixture();
        let d = tmp.path();
        write(d, "src/lib.rs", LIB_NEW);
        write(d, "Cargo.lock", "# two\n");
        write(d, "src/fresh.rs", "pub fn fresh_one() {}\nsecond\n");
        write(d, "logo.png", "not really a png");
        let r = review(d, CompareSpec::WorkingTree).await.unwrap();
        assert_eq!(paths(&r), ["src/fresh.rs", "src/lib.rs"]);
        assert_eq!(counts(&r, "src/lib.rs"), (2, 2));
        assert_eq!(counts(&r, "src/fresh.rs"), (2, 0));
        assert_eq!(r.file("src/fresh.rs").unwrap().status, ChangeStatus::Added);
        assert_eq!(r.file("src/lib.rs").unwrap().status, ChangeStatus::Modified);
        let hidden: Vec<(&str, usize, usize)> = r
            .hidden
            .iter()
            .map(|h| (h.path.as_str(), h.added, h.removed))
            .collect();
        assert_eq!(hidden, [("Cargo.lock", 1, 1), ("logo.png", 0, 0)]);
        assert_eq!(r.repo_root, std::fs::canonicalize(d).unwrap());
        assert_eq!(r.source_label, "");
        assert_eq!((r.total_added(), r.total_removed()), (4, 2));
    }

    #[tokio::test]
    async fn a_folder_inside_the_repo_filters_but_paths_stay_repo_relative() {
        let tmp = fixture();
        let d = tmp.path();
        write(d, "src/lib.rs", LIB_NEW);
        write(d, "other/x.rs", "fn x() {}\n");
        let r = review(&d.join("src"), CompareSpec::WorkingTree)
            .await
            .unwrap();
        assert_eq!(paths(&r), ["src/lib.rs"]);
        write(d, "src/new.rs", "fn n() {}\n");
        let r = review(&d.join("src"), CompareSpec::WorkingTree)
            .await
            .unwrap();
        assert_eq!(paths(&r), ["src/lib.rs", "src/new.rs"]);
        assert_eq!(counts(&r, "src/new.rs"), (1, 0));
        assert!(r.diffs.load_diff("src/new.rs").await.is_ok());
    }

    #[tokio::test]
    async fn reviews_two_refs_against_their_merge_base() {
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
        let r = review(
            d,
            CompareSpec::Refs {
                base: "main".into(),
                head: "feature".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(r.source_label, "main..feature");
        assert_eq!(paths(&r), ["src/lib.rs"]);
        assert_eq!(counts(&r, "src/lib.rs"), (2, 2));
        // The new side is the head commit, not the working tree.
        write(d, "src/lib.rs", "pub fn changed_on_disk() {}\n");
        let diff = r.diffs.load_diff("src/lib.rs").await.unwrap();
        assert_eq!((diff.added, diff.removed), (2, 2));
        let branches = list_branches(d, false).await.unwrap();
        assert_eq!(branches.branches, ["feature", "main"]);
        assert_eq!(branches.default_base.as_deref(), Some("main"));
        assert_eq!(branches.current.as_deref(), Some("main"));
        let bad = review(
            d,
            CompareSpec::Refs {
                base: "--output=x".into(),
                head: "feature".into(),
            },
        )
        .await;
        assert!(matches!(bad, Err(ReviewError::Failed(_))));
    }

    #[tokio::test]
    async fn an_unborn_repo_diffs_against_the_empty_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        git(d, &["init", "-q"]);
        write(d, "a.rs", "pub fn first() {}\n");
        write(d, "b.rs", "pub fn second() {}\n\n// x\n");
        git(d, &["add", "a.rs"]);
        let r = review(d, CompareSpec::WorkingTree).await.unwrap();
        assert_eq!(paths(&r), ["a.rs", "b.rs"]);
        assert_eq!(counts(&r, "a.rs"), (1, 0));
        assert_eq!(counts(&r, "b.rs"), (3, 0));
        assert!(r
            .files
            .iter()
            .all(|f| f.status == ChangeStatus::Added && f.from.is_none()));
        let diff = r.diffs.load_diff("a.rs").await.unwrap();
        assert_eq!((diff.added, diff.removed), (1, 0));
    }

    #[tokio::test]
    async fn not_a_repo_is_reported() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            review(tmp.path(), CompareSpec::WorkingTree)
                .await
                .unwrap_err(),
            ReviewError::NotARepo
        );
    }

    #[tokio::test]
    async fn every_changed_file_is_listed_without_a_cap() {
        let tmp = fixture();
        let d = tmp.path();
        for i in 0..60 {
            write(d, &format!("m/f{i:03}.rs"), &format!("fn a{i}() {{}}\n"));
        }
        git(d, &["add", "-A"]);
        git(d, &["commit", "-q", "-m", "many"]);
        for i in 0..60 {
            write(
                d,
                &format!("m/f{i:03}.rs"),
                &format!("fn a{i}() {{ 1; }}\nextra\n"),
            );
        }
        write(d, "m/untracked.rs", "x\n");
        let r = review(d, CompareSpec::WorkingTree).await.unwrap();
        assert_eq!(r.files.len(), 61);
        assert!(r.files.windows(2).all(|w| w[0].path < w[1].path));
        assert_eq!(counts(&r, "m/f007.rs"), (2, 1));
        assert!(r.hidden.is_empty());
    }

    #[tokio::test]
    async fn more_than_the_ceiling_reports_the_rest_as_hidden() {
        let tmp = fixture();
        let d = tmp.path();
        for i in 0..MAX_CHANGED + 5 {
            write(d, &format!("u/f{i:04}.txt"), "x\n");
        }
        let r = review(d, CompareSpec::WorkingTree).await.unwrap();
        assert_eq!(r.files.len(), MAX_CHANGED);
        assert_eq!(r.hidden.len(), 5);
        assert!(r.hidden.iter().all(|h| h.path.starts_with("u/f")));
        // The first files by path are kept.
        assert_eq!(r.files[0].path, "u/f0000.txt");
    }

    #[tokio::test]
    async fn numstat_counts_a_rename_with_edits_and_hides_binary_files() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        git(d, &["init", "-q"]);
        let old: String = (0..10).map(|i| format!("line {i}\n")).collect();
        write(d, "a.txt", &old);
        write(d, "same.txt", "keep\n");
        std::fs::write(d.join("bin.dat"), [0u8, 1, 2, 0xff]).unwrap();
        git(d, &["add", "."]);
        git(d, &["commit", "-qm", "init"]);
        std::fs::create_dir_all(d.join("dir")).unwrap();
        git(d, &["mv", "a.txt", "dir/b.txt"]);
        write(d, "dir/b.txt", &old.replace("line 3", "LINE 3"));
        std::fs::write(d.join("bin.dat"), [9u8, 0, 0, 1]).unwrap();
        let r = review(d, CompareSpec::WorkingTree).await.unwrap();
        assert_eq!(paths(&r), ["dir/b.txt"]);
        let f = r.file("dir/b.txt").unwrap();
        assert_eq!(f.status, ChangeStatus::Renamed);
        assert_eq!(f.from.as_deref(), Some("a.txt"));
        assert_eq!((f.added, f.removed), (1, 1));
        assert_eq!(
            r.hidden,
            [HiddenFile {
                path: "bin.dat".into(),
                added: 0,
                removed: 0
            }]
        );
    }

    #[test]
    fn parses_numstat_records() {
        let out = "3\t1\tsrc/a.rs\0-\t-\tbin.dat\0\
                   2\t0\t\0old name.rs\0new name.rs\0\
                   0\t0\tmode.sh\0";
        let map = parse_numstat(out);
        assert_eq!(map["src/a.rs"], Some((3, 1)));
        assert_eq!(map["bin.dat"], None);
        assert_eq!(map["new name.rs"], Some((2, 0)));
        assert_eq!(map["mode.sh"], Some((0, 0)));
        assert!(!map.contains_key("old name.rs"));
        assert!(parse_numstat("").is_empty());
        assert!(parse_numstat("junk\0").is_empty());
        // A rename cut off after its first name does not panic.
        assert!(parse_numstat("1\t1\t\0only").is_empty());
    }

    #[tokio::test]
    async fn a_pure_rename_stays_in_the_files_with_no_lines() {
        let tmp = fixture();
        let d = tmp.path();
        git(d, &["mv", "src/app.rs", "src/main_app.rs"]);
        let r = review(d, CompareSpec::WorkingTree).await.unwrap();
        let f = r.file("src/main_app.rs").unwrap();
        assert_eq!(f.status, ChangeStatus::Renamed);
        assert_eq!((f.added, f.removed), (0, 0));
        assert_eq!(f.from.as_deref(), Some("src/app.rs"));
    }

    /// A working tree with one file of each kind of change.
    fn each_kind() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        git(d, &["init", "-q"]);
        write(d, "m.txt", "a\nb\n");
        write(d, "d.txt", "gone\n");
        let r: String = (1..=8).map(|i| format!("{i}\n")).collect();
        write(d, "r.txt", &r);
        git(d, &["add", "."]);
        git(d, &["commit", "-qm", "init"]);
        write(d, "m.txt", "a\nB\n");
        write(d, "new.txt", "n\n");
        git(d, &["add", "new.txt"]);
        std::fs::remove_file(d.join("d.txt")).unwrap();
        git(d, &["mv", "r.txt", "r2.txt"]);
        write(d, "r2.txt", &r.replace("5\n", "five\n"));
        write(d, "u.txt", "u1\nu2\n");
        tmp
    }

    #[tokio::test]
    async fn loads_the_diff_of_each_kind_of_change() {
        let tmp = each_kind();
        let r = review(tmp.path(), CompareSpec::WorkingTree).await.unwrap();
        assert_eq!(paths(&r), ["d.txt", "m.txt", "new.txt", "r2.txt", "u.txt"]);
        let load = |p: &'static str| {
            let diffs = r.diffs.clone();
            async move {
                let d = diffs.load_diff(p).await.unwrap();
                (d.added, d.removed)
            }
        };
        assert_eq!(load("m.txt").await, (1, 1));
        assert_eq!(load("new.txt").await, (1, 0));
        assert_eq!(load("d.txt").await, (0, 1));
        assert_eq!(load("r2.txt").await, (1, 1));
        assert_eq!(load("u.txt").await, (2, 0));
        let diff = r.diffs.load_diff("m.txt").await.unwrap();
        assert!(diff.path.ends_with("m.txt"));
        assert!(r.diffs.load_diff("logo.png").await.is_err());
    }

    #[tokio::test]
    async fn loads_added_deleted_and_renamed_diffs_between_refs() {
        let tmp = each_kind();
        let d = tmp.path();
        git(d, &["add", "-A"]);
        git(d, &["commit", "-qm", "change"]);
        let r = review(
            d,
            CompareSpec::Refs {
                base: "HEAD~1".into(),
                head: "HEAD".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(r.files.len(), 5);
        assert_eq!(r.file("u.txt").unwrap().status, ChangeStatus::Added);
        for (p, want) in [
            ("m.txt", (1, 1)),
            ("new.txt", (1, 0)),
            ("d.txt", (0, 1)),
            ("r2.txt", (1, 1)),
            ("u.txt", (2, 0)),
        ] {
            let diff = r.diffs.load_diff(p).await.unwrap();
            assert_eq!((diff.added, diff.removed), want, "{p}");
        }
    }

    #[tokio::test]
    async fn unified_text_covers_tracked_renamed_and_untracked_files() {
        let tmp = each_kind();
        let r = review(tmp.path(), CompareSpec::WorkingTree).await.unwrap();
        let order: Vec<String> = ["u.txt", "m.txt", "r2.txt", "d.txt", "new.txt"]
            .map(String::from)
            .to_vec();
        let got = r.diffs.unified(&order, 10_000, 100_000).await;
        let names: Vec<&str> = got.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(names, ["u.txt", "m.txt", "r2.txt", "d.txt", "new.txt"]);
        let text = |p: &str| &got.iter().find(|(n, _)| n == p).unwrap().1;
        assert!(text("u.txt").contains("--- /dev/null"));
        assert!(text("u.txt").contains("@@ -0,0 +1,2 @@\n+u1\n+u2\n"));
        assert!(text("m.txt").contains("-b\n+B"));
        assert!(text("r2.txt").contains("rename from r.txt"));
        assert!(text("r2.txt").contains("+five"));
        assert!(text("d.txt").contains("-gone"));
        assert!(text("new.txt").contains("+n"));
    }

    #[tokio::test]
    async fn unified_text_is_cut_per_file_and_in_total() {
        let tmp = fixture();
        let d = tmp.path();
        let long = |tag: &str| -> String { (0..300).map(|i| format!("{tag} é{i}\n")).collect() };
        for name in ["a", "b", "c"] {
            write(d, &format!("{name}.txt"), &long(name));
        }
        git(d, &["add", "-A"]);
        git(d, &["commit", "-qm", "files"]);
        for name in ["a", "b", "c"] {
            write(d, &format!("{name}.txt"), &long("changed"));
        }
        let r = review(d, CompareSpec::WorkingTree).await.unwrap();
        let order: Vec<String> = ["a.txt", "b.txt", "c.txt"].map(String::from).to_vec();
        let got = r.diffs.unified(&order, 400, 100_000).await;
        assert_eq!(got.len(), 3);
        for (_, t) in &got {
            assert!(t.len() <= 400, "{}", t.len());
            assert!(t.ends_with(TRUNCATED));
        }
        // Total: the first two use 900 of 1000, the third gets what is left.
        let got = r.diffs.unified(&order, 450, 1000).await;
        assert!(got.iter().map(|(_, t)| t.len()).sum::<usize>() <= 1000);
        assert_eq!(got[0].0, "a.txt");
        assert!(got.len() >= 2);
        // Nothing left means nothing returned, and no paths means none either.
        assert!(r.diffs.unified(&order, 400, 0).await.is_empty());
        assert!(r.diffs.unified(&[], 400, 400).await.is_empty());
    }

    #[test]
    fn a_prs_page_becomes_context_with_links_and_tolerates_nulls() {
        let extras: PrExtras = serde_json::from_str(
            r#"{"author":{"login":"ana"},"isDraft":false,"reviewDecision":"CHANGES_REQUESTED",
            "body":"Shows the brand.\n\nMore.","labels":[{"name":"ui"}],
            "comments":[{"author":{"login":"bo"},"body":"works\n on qa","url":"https://h/o/r/pull/1#c1"},
                        {"author":null,"body":"  ","url":""}],
            "reviews":[{"author":{"login":"cy"},"state":"APPROVED","body":""},
                       {"author":{"login":"di"},"state":"CHANGES_REQUESTED","body":"fix the null"},
                       {"author":{"login":"ed"},"state":"PENDING","body":"draft"}],
            "commits":[{"messageHeadline":"feat: brand"}],
            "statusCheckRollup":[{"name":"build","conclusion":"FAILURE","status":"COMPLETED"},
                                 {"context":"lint","state":"SUCCESS"}]}"#,
        )
        .unwrap();
        let inline: Vec<InlineComment> = serde_json::from_str(
            r#"[{"user":{"login":"di"},"path":"a.ts","line":7,"body":"null here","html_url":"https://h/o/r/pull/1#r2"}]"#,
        )
        .unwrap();
        let got = pr_context(&extras, &inline);
        for want in [
            "author @ana; review decision CHANGES_REQUESTED; labels ui",
            "Description:\nShows the brand.\n\nMore.",
            "- feat: brand",
            "Checks: 2 in all, 1 failing.\n- build failed",
            "- @cy APPROVED\n",
            "- @di CHANGES_REQUESTED: fix the null",
            "- @bo (https://h/o/r/pull/1#c1): works on qa",
            "- @di on a.ts:7 (https://h/o/r/pull/1#r2): null here",
        ] {
            assert!(got.contains(want), "{want}\n---\n{got}");
        }
        assert!(!got.contains("PENDING"), "an unsent review is not said");
        // gh sends null for what it has none of; none of it fails the read.
        let bare: PrExtras = serde_json::from_str(
            r#"{"author":null,"body":null,"labels":null,"comments":null,"reviews":null,"commits":null,"statusCheckRollup":null,"reviewDecision":null}"#,
        )
        .unwrap();
        assert_eq!(pr_context(&bare, &[]), "");
        assert_eq!(pr_context(&PrExtras::default(), &[]), "");
    }

    #[test]
    fn a_description_is_shown_without_template_comments_and_is_cut() {
        assert_eq!(shown_body(""), "");
        assert_eq!(
            shown_body("<!-- fill me -->\r\n## Why\r\nBecause.<!-- a\nb -->\n\n"),
            "## Why\nBecause."
        );
        // An unclosed comment hides the rest, like GitHub.
        assert_eq!(shown_body("Keep\n<!-- never closed\nlost"), "Keep");
        let long = "é".repeat(BODY_MAX + 5);
        let got = shown_body(&long);
        assert_eq!(got.chars().count(), BODY_MAX + 1);
        assert!(got.ends_with('…'));
    }

    #[test]
    fn the_context_is_cut_and_keeps_the_latest_comments() {
        let comments: Vec<PrComment> = (0..PR_COMMENTS + 5)
            .map(|i| PrComment {
                author: None,
                body: format!("c{i}"),
                url: String::new(),
            })
            .collect();
        let got = pr_context(
            &PrExtras {
                comments,
                ..PrExtras::default()
            },
            &[],
        );
        assert!(!got.contains("c4\n") && got.contains("c5\n") && got.contains("c14"));
        let long = "é ".repeat(CONTEXT_MAX);
        let got = pr_context(
            &PrExtras {
                body: long,
                ..PrExtras::default()
            },
            &[],
        );
        assert!(got.chars().count() <= CONTEXT_MAX);
    }

    #[test]
    fn whether_i_approve_is_my_latest_verdict_among_the_reviews() {
        let review = |who: &str, state: &str| PrReview {
            author: Some(PrOwner { login: who.into() }),
            state: state.into(),
            body: String::new(),
        };
        assert!(!approves(&[], "me"));
        assert!(
            approves(&[review("Me", "APPROVED")], "me"),
            "case does not matter"
        );
        assert!(!approves(&[review("you", "APPROVED")], "me"), "not mine");
        assert!(approves(
            &[review("me", "APPROVED"), review("me", "COMMENTED")],
            "me"
        ));
        assert!(!approves(
            &[review("me", "APPROVED"), review("me", "CHANGES_REQUESTED")],
            "me"
        ));
        assert!(!approves(
            &[review("me", "APPROVED"), review("me", "DISMISSED")],
            "me"
        ));
        assert!(approves(
            &[review("me", "CHANGES_REQUESTED"), review("me", "APPROVED")],
            "me"
        ));
        assert_eq!(host_of("https://github.com/o/r/pull/1"), Some("github.com"));
        assert_eq!(host_of("nonsense"), None);
    }

    #[tokio::test]
    async fn an_approval_never_takes_a_link_that_looks_like_an_option() {
        // Rejected before any `gh` runs: nothing reaches GitHub from a test.
        for url in ["--web", "", "https://h/o/r/pull/1\n--body=x"] {
            assert!(matches!(
                approve_pr(Path::new("/"), url).await,
                Err(ReviewError::Failed(_))
            ));
        }
    }

    #[test]
    fn a_pr_link_gives_the_host_and_the_rest_path() {
        assert_eq!(
            pr_endpoint("https://github.com/o/r/pull/7"),
            Some(("github.com", "repos/o/r/pulls/7".to_string()))
        );
        assert_eq!(
            pr_endpoint("https://ghe.corp.example/team/repo/pull/12/files?x=1#y"),
            Some(("ghe.corp.example", "repos/team/repo/pulls/12".to_string()))
        );
        for bad in [
            "",
            "nonsense",
            "https://github.com/o/r/pull/x",
            "https://github.com/o/r",
        ] {
            assert_eq!(pr_endpoint(bad), None, "{bad}");
        }
    }

    #[test]
    fn what_github_refuses_a_comment_for_is_read_from_its_answer() {
        assert_eq!(
            api_error_text(
                r#"{"message":"Unprocessable Entity","errors":["pull_request_review_thread.line must be part of the diff"],"status":"422"}"#
            )
            .as_deref(),
            Some("Unprocessable Entity: pull_request_review_thread.line must be part of the diff")
        );
        assert_eq!(
            api_error_text(r#"{"message":"Validation Failed","errors":[{"message":"bad path"}]}"#)
                .as_deref(),
            Some("Validation Failed: bad path")
        );
        assert_eq!(
            api_error_text(r#"{"message":"Not Found"}"#).as_deref(),
            Some("Not Found")
        );
        assert_eq!(api_error_text(""), None);
        assert_eq!(api_error_text("not json"), None);
    }

    #[tokio::test]
    async fn a_comment_is_refused_before_gh_when_anything_is_off() {
        let ok = LineComment {
            url: "https://github.com/o/r/pull/7".into(),
            head: "a".repeat(40),
            path: "src/a.rs".into(),
            line: 3,
            body: "text".into(),
        };
        let bad = [
            LineComment {
                url: "--web".into(),
                ..ok.clone()
            },
            LineComment {
                url: "https://github.com/o/r".into(),
                ..ok.clone()
            },
            LineComment {
                head: "main".into(),
                ..ok.clone()
            },
            LineComment {
                path: String::new(),
                ..ok.clone()
            },
            LineComment {
                line: 0,
                ..ok.clone()
            },
            LineComment {
                body: "  \n".into(),
                ..ok.clone()
            },
        ];
        // Rejected before any `gh` runs: nothing reaches GitHub from a test.
        for c in &bad {
            assert!(
                matches!(
                    post_line_comment(Path::new("/"), c).await,
                    Err(ReviewError::Failed(_))
                ),
                "{c:?}"
            );
        }
    }

    #[test]
    fn a_prs_state_is_read_from_gh() {
        assert_eq!(pr_state_of("MERGED", false), Some(PrState::Merged));
        assert_eq!(pr_state_of("MERGED", true), Some(PrState::Merged));
        assert_eq!(pr_state_of("CLOSED", false), Some(PrState::Closed));
        assert_eq!(pr_state_of("OPEN", false), Some(PrState::Open));
        assert_eq!(pr_state_of("OPEN", true), Some(PrState::Draft));
        assert_eq!(
            pr_state_of("", false),
            None,
            "an old gh or an unknown state says nothing"
        );
        let pr: PrView = serde_json::from_str(
            r#"{"baseRefOid":"a","headRefOid":"b","number":1,"title":"t","url":"u","state":"MERGED","isDraft":false}"#,
        )
        .unwrap();
        assert_eq!(pr_state_of(&pr.state, pr.is_draft), Some(PrState::Merged));
    }

    #[test]
    fn truncation_keeps_char_boundaries_and_marks_the_cut() {
        let text = "é".repeat(100);
        let cut = truncate(text.clone(), 51);
        assert!(cut.len() <= 51);
        assert!(cut.ends_with(TRUNCATED));
        assert!(cut.starts_with('é'));
        assert_eq!(truncate("short".into(), 100), "short");
        assert_eq!(truncate(text.clone(), text.len()), text);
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

    #[test]
    fn refs_and_ids_cannot_read_as_options() {
        assert!(safe_arg("main").is_ok());
        for bad in ["", "--web", "-x", "a\nb", "a\0b"] {
            assert!(safe_arg(bad).is_err(), "{bad:?}");
        }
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
        let r = review(
            &client,
            CompareSpec::Refs {
                base: "main".into(),
                head: "qa".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(r.source_label, "main..qa");
        assert_eq!(paths(&r), ["src/lib.rs"]);

        // An updated remote branch is fetched again when named with its remote.
        write(
            &work,
            "src/lib.rs",
            "pub fn base() { 1; }\n\npub fn second() {}\n",
        );
        git(&work, &["commit", "-qam", "qa update"]);
        git(&work, &["push", "-q", "origin", "qa"]);
        let r = review(
            &client,
            CompareSpec::Refs {
                base: "main".into(),
                head: "origin/qa".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(r.source_label, "main..origin/qa");
        assert_eq!(counts(&r, "src/lib.rs"), (3, 1));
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
            review(tmp.path(), CompareSpec::GitHubPr("--web".into())).await,
            Err(ReviewError::Failed(_))
        ));
        // A commit the repo lacks, from a remote that cannot serve it, is not a local PR.
        let missing = "f".repeat(40);
        assert!(ensure_commit(&repo, "no-such-remote", &missing, &missing)
            .await
            .is_err());
    }
    // a workspace folder whose name holds a glob character reads as a pattern.
    #[tokio::test]
    async fn glob_in_workspace_folder_name() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        git(d, &["init", "-q"]);
        write(d, "pkg[1]/a.rs", "fn a() {}\n");
        write(d, "pkg1/b.rs", "fn b() {}\n");
        git(d, &["add", "."]);
        git(d, &["commit", "-qm", "init"]);
        write(d, "pkg[1]/a.rs", "fn a2() {}\n");
        write(d, "pkg[1]/new.rs", "fn n() {}\n");
        write(d, "pkg1/b.rs", "fn b2() {}\n");
        let r = review(&d.join("pkg[1]"), CompareSpec::WorkingTree)
            .await
            .unwrap();
        assert_eq!(
            paths(&r),
            ["pkg[1]/a.rs", "pkg[1]/new.rs"],
            "{:?}",
            paths(&r)
        );
    }

    // the head ref is stored by name, not by commit.
    #[tokio::test]
    async fn head_ref_moves_after_the_review() {
        let tmp = fixture();
        let d = tmp.path();
        git(d, &["checkout", "-q", "-b", "feature"]);
        write(d, "src/lib.rs", LIB_NEW);
        git(d, &["commit", "-qam", "change"]);
        let r = review(
            d,
            CompareSpec::Refs {
                base: "main".into(),
                head: "feature".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(counts(&r, "src/lib.rs"), (2, 2));
        write(d, "src/lib.rs", "one\ntwo\nthree\nfour\nfive\nsix\n");
        git(d, &["commit", "-qam", "more"]);
        let diff = r.diffs.load_diff("src/lib.rs").await.unwrap();
        assert_eq!(
            (diff.added, diff.removed),
            (2, 2),
            "diff shows {:?}",
            (diff.added, diff.removed)
        );
    }

    // odd names, renames with edits, mode-only, typechange, CRLF.
    #[tokio::test]
    async fn odd_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        git(d, &["init", "-q"]);
        write(d, "a b/x y.rs", "1\n2\n3\n4\n5\n6\n7\n8\n");
        write(d, "-dash.rs", "d\n");
        write(d, "q\"uote.rs", "q\n");
        write(d, "\u{e9}t\u{e9}.rs", "e\n");
        write(d, "tab\there.rs", "t\n");
        write(d, "mode.sh", "echo\n");
        write(d, "link_me.txt", "x\n");
        write(d, "crlf.txt", "a\r\nb\r\n");
        git(d, &["add", "."]);
        git(d, &["commit", "-qm", "init"]);
        git(d, &["mv", "a b/x y.rs", "a b/z w.rs"]);
        write(d, "a b/z w.rs", "1\n2\n3\n4\n5\n6\n7\nEIGHT\n");
        write(d, "-dash.rs", "d2\n");
        write(d, "q\"uote.rs", "q2\n");
        write(d, "\u{e9}t\u{e9}.rs", "e2\n");
        write(d, "tab\there.rs", "t2\n");
        write(d, "crlf.txt", "a\r\nb2\r\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let p = d.join("mode.sh");
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::remove_file(d.join("link_me.txt")).unwrap();
            std::os::unix::fs::symlink("/etc/hosts", d.join("link_me.txt")).unwrap();
        }
        let r = review(d, CompareSpec::WorkingTree).await.unwrap();
        for f in r.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>() {
            assert!(r.diffs.load_diff(&f).await.is_ok(), "{f}");
            assert!(
                !r.diffs
                    .unified(std::slice::from_ref(&f), 5000, 5000)
                    .await
                    .is_empty(),
                "{f}"
            );
        }
        assert_eq!(r.files.len(), 8);
    }

    // aborting a run kills `git` but not the helper it spawned.
    #[cfg(unix)]
    #[tokio::test]
    async fn aborted_fetch_leaves_its_transport_running() {
        let tmp = fixture();
        let other = fixture();
        let d = tmp.path();
        let pidfile = d.join("helper.pid");
        let script = d.join("slow.sh");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\necho $$ > {}\nexec sleep 300\n",
                pidfile.display()
            ),
        )
        .unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        git(
            d,
            &["remote", "add", "origin", other.path().to_str().unwrap()],
        );
        git(
            d,
            &[
                "config",
                "remote.origin.uploadpack",
                script.to_str().unwrap(),
            ],
        );
        // The app aborts the task (a new run, a repo switch, closing the window).
        let task = tokio::spawn({
            let d = d.to_path_buf();
            async move { list_branches(&d, true).await }
        });
        tokio::time::sleep(Duration::from_millis(1500)).await;
        task.abort();
        let _ = task.await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let pid: i32 = std::fs::read_to_string(&pidfile)
            .expect("helper started")
            .trim()
            .parse()
            .unwrap();
        let alive = std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .unwrap()
            .success();
        if alive {
            let _ = std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .status();
        }
        assert!(
            !alive,
            "helper pid {pid} is still running after the run was aborted"
        );
    }

    // the 2000-file ceiling is applied before noise is dropped.
    #[tokio::test]
    async fn noise_files_use_up_the_ceiling_before_real_code() {
        let tmp = fixture();
        let d = tmp.path();
        write(d, "src/lib.rs", LIB_NEW);
        for i in 0..(MAX_CHANGED + 50) {
            write(d, &format!("assets/img{i:05}.png"), "x");
        }
        let r = review(d, CompareSpec::WorkingTree).await.unwrap();
        assert!(
            paths(&r).contains(&"src/lib.rs"),
            "a modified source file ended up hidden: files={} hidden={}",
            r.files.len(),
            r.hidden.len()
        );
    }

    // `git rm --cached` leaves one path both deleted and untracked.
    #[tokio::test]
    async fn an_untracked_but_kept_file_is_listed_once() {
        let tmp = fixture();
        let d = tmp.path();
        git(d, &["rm", "-q", "--cached", "src/app.rs"]);
        let r = review(d, CompareSpec::WorkingTree).await.unwrap();
        let n = r.files.iter().filter(|f| f.path == "src/app.rs").count();
        assert_eq!(
            n,
            1,
            "src/app.rs is listed {n} times: {:?}",
            r.files
                .iter()
                .map(|f| (&f.path, f.status))
                .collect::<Vec<_>>()
        );
    }
}
