//! The data of a Changes Review run. Every collection is ordered, so the same input always yields the
//! same review and the same treemap.

use std::path::PathBuf;

use super::source::DiffSource;

/// Why a run failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReviewError {
    #[error("git is not installed")]
    GitMissing,
    #[error("not a git repository")]
    NotARepo,
    #[error("the GitHub CLI (gh) is not installed")]
    GhMissing,
    #[error("the GitHub CLI (gh) is not signed in")]
    GhUnauthenticated,
    #[error("the pull request's repository is not a remote of this repo")]
    PrNotLocal,
    #[error("{0}")]
    Failed(String),
}

/// What is compared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompareSpec {
    /// `HEAD` (the empty tree of an unborn repo) against the working tree plus untracked files.
    WorkingTree,
    /// `merge-base(base, head)` against `head`.
    Refs { base: String, head: String },
    /// A GitHub PR (number, URL or branch): `merge-base(base, head)` against its head commit.
    GitHubPr(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
}

/// What a file is for, from its path alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileRole {
    Source,
    Test,
    /// Manifests, lockfile-adjacent settings, CI, build and infra files.
    Config,
    Docs,
}

/// How dangerous a change looks. `Low < Medium < High`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Risk {
    #[default]
    Low,
    Medium,
    High,
}

/// Why the heuristic raised a file's risk; shown as the chip's hover text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RiskReason {
    /// The path names something sensitive (auth, security, migrations, CI, infrastructure, ...).
    SensitivePath,
    /// A dependency manifest changed.
    Manifest,
    /// A source file was deleted.
    DeletedCode,
    /// A large change.
    LargeChange,
    /// Source changed and no test file in the review looks related.
    NoTestChange,
}

/// One changed file that gets a tile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewFile {
    /// Repo-relative, `/`-separated.
    pub path: String,
    /// Where a renamed file came from.
    pub from: Option<String>,
    pub status: ChangeStatus,
    pub added: usize,
    pub removed: usize,
    pub role: FileRole,
    /// The heuristic baseline (see `risk.rs`); an AI answer may override it for display.
    pub risk: Risk,
    pub reasons: Vec<RiskReason>,
}

impl ReviewFile {
    pub fn lines(&self) -> usize {
        self.added + self.removed
    }
}

/// A changed file left off the map: lockfiles, generated, minified, media and binary files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HiddenFile {
    pub path: String,
    pub added: usize,
    pub removed: usize,
}

/// The local and remote branch names, plus the repo's default base and current branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchList {
    pub branches: Vec<String>,
    pub default_base: Option<String>,
    pub current: Option<String>,
}

/// Where a GitHub PR stands; shown to the user, it never changes how the PR is reviewed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrState {
    Open,
    Draft,
    Merged,
    Closed,
}

#[derive(Clone, Debug)]
pub struct Review {
    pub repo_root: PathBuf,
    /// The folder that was analyzed (a workspace may sit in a subfolder of the repo): the only
    /// place anything reads files from on this review's behalf, the AI review included.
    pub analyzed_dir: PathBuf,
    /// What was compared: `main..feature` or `#12 Fix the thing`; empty for the working tree,
    /// which the UI names itself.
    pub source_label: String,
    /// The PR's state when the source is a GitHub PR.
    pub pr_state: Option<PrState>,
    /// The PR's page, what an approval is sent to; empty when the source is not a PR.
    pub pr_url: String,
    /// The commit at the PR's head, what a comment on a line of its diff is anchored to; empty when
    /// the source is not a PR.
    pub pr_head: String,
    /// Whether the account `gh` is signed in with already approves the PR; `None` when `gh` could
    /// not say, or the source is not a PR.
    pub pr_approved: Option<bool>,
    /// What people wrote about the change: a PR's description and latest comments, as plain text
    /// already cut to a size a prompt can carry; empty for any other source.
    pub context: String,
    /// A PR's description as the author wrote it (markdown), cut to a size the window can show;
    /// empty for any other source or when `gh` could not say.
    pub pr_body: String,
    /// Every changed file that is not hidden, sorted by path. At most `MAX_CHANGED`; the rest is in `hidden`.
    pub files: Vec<ReviewFile>,
    pub hidden: Vec<HiddenFile>,
    /// Loads a file's diff or its unified text later, off the UI thread.
    pub diffs: DiffSource,
}

impl Review {
    pub fn total_added(&self) -> usize {
        self.files.iter().map(|f| f.added).sum()
    }

    pub fn total_removed(&self) -> usize {
        self.files.iter().map(|f| f.removed).sum()
    }

    pub fn file(&self, path: &str) -> Option<&ReviewFile> {
        self.files.iter().find(|f| f.path == path)
    }
}
