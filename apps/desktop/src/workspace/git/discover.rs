//! Finds the git repositories inside a workspace folder: nested repos, submodules, worktrees,
//! and repos reached through symlinks that stay inside the workspace. Blocking; the caller runs
//! it off the UI thread.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Folders never walked (a repo inside one is not listed).
const SKIP_DIRS: [&str; 7] = [
    ".git",
    ".hg",
    ".venv",
    "node_modules",
    "target",
    "dist",
    "build",
];
/// Top-level folders of the home folder that macOS guards with a privacy prompt.
pub const MACOS_PROTECTED: [&str; 7] = [
    "Desktop",
    "Documents",
    "Downloads",
    "Library",
    "Movies",
    "Music",
    "Pictures",
];
const MAX_DEPTH: usize = 8;
const MAX_ENTRIES: usize = 25_000;
const MAX_TIME: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepoKind {
    /// The workspace folder itself.
    Root,
    Nested,
    Submodule,
    Worktree,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoInfo {
    /// Where the walk found it, under the workspace folder (never canonicalized).
    pub path: PathBuf,
    pub kind: RepoKind,
    /// Reached through a symlink to a folder inside the workspace.
    pub is_symlink: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Discovery {
    /// Sorted by path.
    pub repos: Vec<RepoInfo>,
    /// Symlinks to folders outside the workspace, relative to it; they are not followed.
    pub external_symlinks: Vec<PathBuf>,
    /// A budget (entries or time) ran out, so repos may be missing.
    pub partial: bool,
    /// The repo around a workspace folder that is none itself (set by the caller).
    pub containing_repo: Option<PathBuf>,
}

/// Walks `root` (see the module docs). On macOS, a home folder skips the guarded folders.
pub fn discover_repos(root: &Path) -> Discovery {
    let guarded = cfg!(target_os = "macos") && dirs::home_dir().is_some_and(|h| h == root);
    discover_with(
        root,
        if guarded { &MACOS_PROTECTED } else { &[] },
        MAX_ENTRIES,
    )
}

#[derive(Default)]
struct Found {
    /// `(repo folder, its kind)`, in walk order.
    repos: Vec<(PathBuf, RepoKind)>,
    external: Vec<PathBuf>,
    /// Symlinked folders inside the workspace that the walk followed.
    links: Vec<PathBuf>,
}

fn discover_with(root: &Path, protected: &'static [&'static str], max_entries: usize) -> Discovery {
    let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let found = Arc::new(Mutex::new(Found::default()));
    let partial = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(AtomicUsize::new(0));
    let started = Instant::now();
    let walk = {
        let (found, partial, seen) = (found.clone(), partial.clone(), seen.clone());
        let root = root.to_path_buf();
        ignore::WalkBuilder::new(&root)
            .hidden(false)
            // A `.gitignore` counts in a folder that is not a git repository too.
            .require_git(false)
            .follow_links(true)
            .max_depth(Some(MAX_DEPTH))
            .filter_entry({
                let (root, canon_root) = (root.clone(), canon_root.clone());
                move |e| {
                    if seen.fetch_add(1, Ordering::Relaxed) >= max_entries
                        || started.elapsed() > MAX_TIME
                    {
                        partial.store(true, Ordering::Relaxed);
                        return false;
                    }
                    let name = e.file_name();
                    if name == ".git" {
                        if let Some(parent) = e.path().parent() {
                            let kind =
                                kind_of(e.path(), e.file_type().is_some_and(|t| t.is_file()));
                            if let Ok(mut f) = found.lock() {
                                f.repos.push((parent.to_path_buf(), kind));
                            }
                        }
                        return false;
                    }
                    let is_dir = e.file_type().is_some_and(|t| t.is_dir());
                    if !is_dir {
                        return true;
                    }
                    if SKIP_DIRS.iter().any(|s| name == *s) {
                        return false;
                    }
                    if e.depth() == 1 && protected.iter().any(|s| name == *s) {
                        return false;
                    }
                    if e.path_is_symlink() {
                        let inside = std::fs::canonicalize(e.path())
                            .is_ok_and(|real| real.starts_with(&canon_root));
                        if let Ok(mut f) = found.lock() {
                            if inside {
                                f.links.push(e.path().to_path_buf());
                            } else {
                                let rel = e.path().strip_prefix(&root).unwrap_or(e.path());
                                f.external.push(rel.to_path_buf());
                            }
                        }
                        return inside;
                    }
                    true
                }
            })
            .build()
    };
    // Errors (a symlink loop, a folder that cannot be read) only skip that entry.
    for _ in walk.flatten() {}

    let found = std::mem::take(&mut *found.lock().unwrap_or_else(|e| e.into_inner()));
    let mut repos = dedupe(found.repos, &found.links, root, &canon_root);
    repos.sort_by(|a, b| a.path.cmp(&b.path));
    let mut external = found.external;
    external.sort();
    Discovery {
        repos,
        external_symlinks: external,
        partial: partial.load(Ordering::Relaxed),
        containing_repo: None,
    }
}

/// One repo per real folder: when a repo is reachable by several paths, the one without a
/// symlink in it wins, else the shortest.
fn dedupe(
    repos: Vec<(PathBuf, RepoKind)>,
    links: &[PathBuf],
    root: &Path,
    canon_root: &Path,
) -> Vec<RepoInfo> {
    let through_link = |p: &Path| links.iter().any(|l| p.starts_with(l));
    let mut best: HashMap<PathBuf, RepoInfo> = HashMap::new();
    for (path, kind) in repos {
        let real = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        let is_symlink = through_link(&path);
        let kind = if path == root || real == canon_root {
            RepoKind::Root
        } else if kind == RepoKind::Root {
            RepoKind::Nested
        } else {
            kind
        };
        let info = RepoInfo {
            path,
            kind,
            is_symlink,
        };
        match best.get(&real) {
            Some(old)
                if (old.is_symlink, old.path.as_os_str().len())
                    <= (info.is_symlink, info.path.as_os_str().len()) => {}
            _ => {
                best.insert(real, info);
            }
        }
    }
    best.into_values().collect()
}

/// The kind a `.git` entry says: a file pointing into `/modules/` is a submodule's, into
/// `/worktrees/` a linked worktree's; a folder (or any other file) is an ordinary repo, which
/// `dedupe` turns into `Root` for the workspace folder itself.
fn kind_of(git: &Path, is_file: bool) -> RepoKind {
    if !is_file {
        return RepoKind::Root;
    }
    let pointer = std::fs::read_to_string(git).unwrap_or_default();
    let target = pointer
        .lines()
        .find_map(|l| l.strip_prefix("gitdir:"))
        .unwrap_or("")
        .replace('\\', "/");
    if target.contains("/modules/") {
        RepoKind::Submodule
    } else if target.contains("/worktrees/") {
        RepoKind::Worktree
    } else {
        RepoKind::Nested
    }
}

/// What `kind_of` says for a repo folder already known (the one a lookup found), `None` when it
/// has no `.git`.
pub fn classify(repo: &Path, root: &Path) -> Option<RepoKind> {
    let git = repo.join(".git");
    let meta = std::fs::metadata(&git).ok()?;
    Some(if repo == root {
        RepoKind::Root
    } else {
        match kind_of(&git, meta.is_file()) {
            RepoKind::Root => RepoKind::Nested,
            other => other,
        }
    })
}

/// The repos of `discovery` that sit directly under `parent` (no other repo between them).
pub fn children<'a>(discovery: &'a Discovery, parent: &Path) -> Vec<&'a RepoInfo> {
    let paths: HashSet<&Path> = discovery.repos.iter().map(|r| r.path.as_path()).collect();
    discovery
        .repos
        .iter()
        .filter(|r| {
            r.path != parent
                && r.path.starts_with(parent)
                && !r
                    .path
                    .ancestors()
                    .skip(1)
                    .take_while(|a| *a != parent)
                    .any(|a| paths.contains(a))
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xade-discover-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // Compare through the real path: the temp folder may itself be a link.
        std::fs::canonicalize(dir).unwrap()
    }

    fn repo(at: &Path) {
        std::fs::create_dir_all(at.join(".git")).unwrap();
    }

    fn paths(d: &Discovery, root: &Path) -> Vec<String> {
        d.repos
            .iter()
            .map(|r| r.path.strip_prefix(root).unwrap().display().to_string())
            .collect()
    }

    #[test]
    fn nested_repos_submodules_and_worktrees_are_found_with_their_kind() {
        let root = temp();
        repo(&root);
        repo(&root.join("apps/web"));
        repo(&root.join("deep/er/lib"));
        let sub = root.join("vendor/sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join(".git"), "gitdir: ../../.git/modules/sub\n").unwrap();
        let wt = root.join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join(".git"), "gitdir: /r/.git/worktrees/wt\n").unwrap();
        // Skipped folders are not walked.
        repo(&root.join("node_modules/pkg"));
        repo(&root.join("target/debug/x"));

        let d = discover_with(&root, &[], MAX_ENTRIES);
        assert_eq!(
            paths(&d, &root),
            ["", "apps/web", "deep/er/lib", "vendor/sub", "wt"]
        );
        let kind = |rel: &str| {
            d.repos
                .iter()
                .find(|r| r.path == root.join(rel))
                .unwrap()
                .kind
        };
        assert_eq!(kind(""), RepoKind::Root);
        assert_eq!(kind("apps/web"), RepoKind::Nested);
        assert_eq!(kind("vendor/sub"), RepoKind::Submodule);
        assert_eq!(kind("wt"), RepoKind::Worktree);
        assert!(!d.partial && d.external_symlinks.is_empty());
        assert!(d.repos.iter().all(|r| !r.is_symlink));

        // Tree shape: `vendor/sub` hangs under the root, `deep/er/lib` too (no repo between).
        let under_root: Vec<_> = children(&d, &root).iter().map(|r| r.path.clone()).collect();
        assert_eq!(under_root.len(), 4);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_repo_inside_a_repo_hangs_under_it_and_gitignored_folders_are_skipped() {
        let root = temp();
        repo(&root.join("outer"));
        repo(&root.join("outer/inner/lib"));
        repo(&root.join("outer/inner"));
        std::fs::write(root.join(".gitignore"), "ignored/\n").unwrap();
        repo(&root.join("ignored/hidden"));
        let d = discover_with(&root, &[], MAX_ENTRIES);
        assert_eq!(
            paths(&d, &root),
            ["outer", "outer/inner", "outer/inner/lib"]
        );
        let kids = |rel: &str| {
            children(&d, &root.join(rel))
                .iter()
                .map(|r| r.path.strip_prefix(&root).unwrap().display().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(kids("outer"), ["outer/inner"]);
        assert_eq!(kids("outer/inner"), ["outer/inner/lib"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_inside_are_followed_once_loops_end_and_outside_ones_are_not_scanned() {
        use std::os::unix::fs::symlink;
        let root = temp();
        let outside = temp();
        repo(&root.join("real/proj"));
        repo(&outside.join("secret"));
        // A link to a repo of the workspace: the same repo twice, listed once, by its real path.
        symlink(root.join("real"), root.join("alias")).unwrap();
        // A link only reachable through a link (a repo that has no other path).
        repo(&root.join("only_via_link_target"));
        symlink(root.join("only_via_link_target"), root.join("linked")).unwrap();
        // A loop back to the workspace.
        symlink(&root, root.join("real/back")).unwrap();
        // A link out of the workspace is recorded and never entered.
        symlink(&outside, root.join("elsewhere")).unwrap();

        let d = discover_with(&root, &[], MAX_ENTRIES);
        let names = paths(&d, &root);
        assert!(names.contains(&"real/proj".to_string()), "{names:?}");
        assert!(
            !names.iter().any(|n| n.starts_with("alias")),
            "one entry per real folder: {names:?}"
        );
        assert!(!names.iter().any(|n| n.contains("secret")), "{names:?}");
        assert_eq!(d.external_symlinks, [PathBuf::from("elsewhere")]);
        // Both paths to the second repo were walked; the real one wins.
        assert!(
            names.contains(&"only_via_link_target".to_string()),
            "{names:?}"
        );
        assert!(d.repos.iter().all(|r| !r.is_symlink), "{:?}", d.repos);
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(outside);
    }

    #[cfg(unix)]
    #[test]
    fn a_repo_only_reachable_through_a_link_is_marked_as_one() {
        use std::os::unix::fs::symlink;
        let root = temp();
        // The target is inside the workspace but hidden from the walk by being a skipped
        // folder name: only the link reaches it.
        repo(&root.join("build/lib"));
        symlink(root.join("build/lib"), root.join("lib")).unwrap();
        let d = discover_with(&root, &[], MAX_ENTRIES);
        assert_eq!(paths(&d, &root), ["lib"]);
        assert!(d.repos[0].is_symlink);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn protected_home_folders_are_skipped() {
        let root = temp();
        repo(&root.join("Documents/x"));
        repo(&root.join("code/x"));
        let d = discover_with(&root, &MACOS_PROTECTED, MAX_ENTRIES);
        assert_eq!(paths(&d, &root), ["code/x"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_budget_that_runs_out_says_the_scan_is_partial() {
        let root = temp();
        for i in 0..20 {
            repo(&root.join(format!("p{i:02}")));
        }
        let d = discover_with(&root, &[], 10);
        assert!(d.partial);
        assert!(d.repos.len() < 20);
        let d = discover_with(&root, &[], MAX_ENTRIES);
        assert!(!d.partial && d.repos.len() == 20);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn classify_reads_the_dot_git_of_a_known_repo() {
        let root = temp();
        repo(&root.join("a"));
        std::fs::create_dir_all(root.join("s")).unwrap();
        std::fs::write(root.join("s/.git"), "gitdir: ../.git/modules/s\n").unwrap();
        std::fs::create_dir_all(root.join("plain")).unwrap();
        assert_eq!(classify(&root.join("a"), &root), Some(RepoKind::Nested));
        assert_eq!(classify(&root.join("s"), &root), Some(RepoKind::Submodule));
        assert_eq!(classify(&root.join("plain"), &root), None);
        repo(&root);
        assert_eq!(classify(&root, &root), Some(RepoKind::Root));
        let _ = std::fs::remove_dir_all(root);
    }
}
