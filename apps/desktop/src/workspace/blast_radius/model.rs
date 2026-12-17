//! The data of a Blast Radius analysis. Every collection is ordered (`BTreeMap`, sorted `Vec`), so
//! the same input always yields the same graph and the same layout.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::workspace::diff::model::DiffData;
use crate::workspace::git::changes::ListError;

/// Why an analysis failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BlastError {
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

impl From<ListError> for BlastError {
    fn from(e: ListError) -> Self {
        match e {
            ListError::GitMissing => BlastError::GitMissing,
            ListError::NotARepo => BlastError::NotARepo,
            ListError::Failed(m) => BlastError::Failed(m),
        }
    }
}

/// One file of a turn: texts held in memory, `rel_path` relative to the analyzed folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnFileInput {
    pub rel_path: String,
    pub old_text: String,
    pub new_text: String,
}

/// What is compared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompareSpec {
    /// The edits of one turn, already in memory; references come from the working tree.
    Turn { files: Vec<TurnFileInput> },
    /// `HEAD` (the empty tree of an unborn repo) against the working tree plus untracked files.
    WorkingTree,
    /// `merge-base(base, head)` against `head`.
    Refs { base: String, head: String },
    /// A GitHub PR (number, URL or branch): `merge-base(base, head)` against its head commit.
    GitHubPr(String),
}

/// A symbol's identity: stable across runs and ordered by file, then name, then line.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId {
    /// Repo-relative, `/`-separated.
    pub path: String,
    /// `Container::name` (`Container.name` in TS/JS and Python), or the file name for a file-level node.
    pub symbol: String,
    /// 1-based line of the declaration: in the new text, or in the old one for a deleted symbol.
    pub start_line: usize,
}

/// The column a node sits in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NodeRole {
    Modified,
    Reference,
    Test,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChangeKind {
    /// The declaration header changed (name, parameters, return type, visibility).
    Signature,
    Body,
    Added,
    Deleted,
}

/// How sure a reference is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RefConfidence {
    /// A comment or string line.
    Low,
    /// The bare name matched.
    NameOnly,
    /// Imported, path-qualified (`a::sym`) or receiver-qualified (`x.sym`).
    Qualified,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolNode {
    pub id: NodeId,
    pub role: NodeRole,
    /// Set on `Modified` nodes.
    pub change: Option<ChangeKind>,
    pub end_line: usize,
    pub added: usize,
    pub removed: usize,
    /// A test file or test function, whether modified or a reference.
    pub is_test: bool,
    /// Set on `Reference` and `Test` nodes: the best of their edges.
    pub confidence: Option<RefConfidence>,
    /// One trimmed line of the call site, on `Reference` and `Test` nodes.
    pub snippet: Option<String>,
}

/// `from` references `to`: a `Reference` or `Test` node pointing at a `Modified` one, or a
/// `Modified` node calling another.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BlastEdge {
    pub from: NodeId,
    pub to: NodeId,
    pub confidence: RefConfidence,
    pub call_line: Option<usize>,
    pub call_snippet: Option<String>,
}

/// Local and remote branch names, plus the repo's default base and current branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchList {
    pub branches: Vec<String>,
    pub default_base: Option<String>,
    pub current: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    pub modified_count: usize,
    /// Symbols whose declaration header changed.
    pub signature_breaks: usize,
    /// Deleted symbols that are still mentioned.
    pub deleted_with_refs: usize,
    pub deleted_live_refs: usize,
    pub reference_count: usize,
    pub reference_files: usize,
    /// Changed symbols (not deleted, not tests) no test references.
    pub untested_count: usize,
    /// Binary, generated, lock, media, submodule and over-cap files left out.
    pub collapsed_noise_files: usize,
    pub total_diff_lines: usize,
}

#[derive(Clone, Debug)]
pub struct BlastGraph {
    pub repo_root: PathBuf,
    /// The folder that was analyzed (a workspace may sit in a subfolder of the repo): the only
    /// place anything reads files from on this graph's behalf, the AI review included.
    pub analyzed_dir: PathBuf,
    /// What was compared: `main..feature` or `#12 Fix the thing`; empty for a turn and the working
    /// tree, which the UI names itself.
    pub source_label: String,
    pub nodes: BTreeMap<NodeId, SymbolNode>,
    /// Sorted by `(from, to, call_line)`.
    pub edges: Vec<BlastEdge>,
    /// Repo-relative path to its diff, for every analyzed file.
    pub file_diffs: BTreeMap<String, DiffData>,
    pub verdict: Verdict,
    /// More than [`AUTO_COLLAPSE_ABOVE`] modified symbols: the layout groups them by file and
    /// keeps the files with a `Signature` or `Deleted` change expanded.
    pub auto_collapsed: bool,
}

pub const AUTO_COLLAPSE_ABOVE: usize = 24;
