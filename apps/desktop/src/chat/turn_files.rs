//! Files a turn changed, found by comparing the working tree before and after it. Unlike the
//! per-call view of `changes_summary`, this sees edits made through Bash too. Each file keeps its
//! exact state before and after, so a rewind can put the tree back as it was.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use similar::{ChangeTag, TextDiff};
use tokio::process::Command;
use tokio::time::timeout;
use xade_runtime::git::{git_status, toplevel, GitState};

/// Bigger or non-UTF-8 files are left out.
const MAX_BYTES: u64 = 512 * 1024;

/// What one path held at one moment. `Unreadable` (over the size limit or not UTF-8) can be
/// neither diffed nor restored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FileState {
    /// Not there.
    #[default]
    Missing,
    Text(String),
    Unreadable,
}

impl FileState {
    fn text(&self) -> &str {
        match self {
            FileState::Text(t) => t,
            _ => "",
        }
    }
}

/// What the changed files of a repo held at one moment.
pub struct Snapshot {
    top: PathBuf,
    files: HashMap<PathBuf, FileState>,
}

/// What a finished turn changed in the working tree.
#[derive(Clone, Debug, Default)]
pub struct TurnChanges {
    /// The user message that started the turn.
    pub prompt_id: Option<uuid::Uuid>,
    /// The turn ended with no snapshot to compare against, so what it changed is unknown:
    /// nothing before it can be rewound without leaving its edits behind.
    pub untracked: bool,
    pub files: Vec<TurnFile>,
}

/// One file a turn changed, with both versions for the diff.
#[derive(Clone, Debug, Default)]
pub struct TurnFile {
    pub path: PathBuf,
    pub added: usize,
    pub removed: usize,
    /// The text before and after; empty when the file was missing or unreadable then.
    pub old: String,
    pub new: String,
    pub old_state: FileState,
    pub new_state: FileState,
}

/// The state of `path` on disk now.
pub fn read_state(path: &Path) -> FileState {
    let Ok(meta) = std::fs::metadata(path) else {
        return FileState::Missing;
    };
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return FileState::Unreadable;
    }
    match std::fs::read(path).map(String::from_utf8) {
        Ok(Ok(text)) => FileState::Text(text),
        Ok(Err(_)) => FileState::Unreadable,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => FileState::Missing,
        Err(_) => FileState::Unreadable,
    }
}

/// The repo's changed files and their state; `None` outside a git repo.
pub async fn snapshot(dir: &Path) -> Option<Snapshot> {
    let GitState::Repo { changed, .. } = git_status(dir).await else {
        return None;
    };
    let top = toplevel(dir).await?;
    // A workspace may be a folder of a bigger repo: only its own files count.
    let root = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    // `changed` also lists parent folders and deleted files: folders are no file, a deleted one
    // is `Missing`.
    let in_root: Vec<PathBuf> = changed
        .into_iter()
        .filter(|p| p.starts_with(&root))
        .collect();
    // A deleted folder is no longer a directory to ask, but it is the parent of a listed path.
    let parents: BTreeSet<&Path> = in_root.iter().flat_map(|p| p.ancestors().skip(1)).collect();
    let files = in_root
        .iter()
        .filter(|p| !p.is_dir() && !parents.contains(p.as_path()))
        .map(|p| (p.clone(), read_state(p)))
        .collect();
    Some(Snapshot { top, files })
}

/// The state of `path` in HEAD: `Missing` when it is not there (a new file), `Unreadable` when
/// git could not say, so nothing is ever deleted on a guess.
async fn committed(top: &Path, path: &Path) -> FileState {
    let Ok(rel) = path.strip_prefix(top) else {
        return FileState::Unreadable;
    };
    let git_rel = if cfg!(windows) {
        rel.to_string_lossy().replace('\\', "/")
    } else {
        rel.to_string_lossy().into_owned()
    };
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(top)
        .arg("show")
        .arg(format!("HEAD:{git_rel}"))
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    xade_core::proc::LeadGroup::no_window(&mut cmd);
    match timeout(Duration::from_secs(2), cmd.output()).await {
        Ok(Ok(out)) if out.status.success() => {
            if out.stdout.len() as u64 > MAX_BYTES {
                return FileState::Unreadable;
            }
            match String::from_utf8(out.stdout) {
                Ok(text) => FileState::Text(text),
                Err(_) => FileState::Unreadable,
            }
        }
        // Git ran and does not have it: a file the repo has never had.
        Ok(Ok(_)) => FileState::Missing,
        _ => FileState::Unreadable,
    }
}

fn count(old: &str, new: &str) -> (usize, usize) {
    let diff = TextDiff::from_lines(old, new);
    diff.iter_all_changes()
        .fold((0, 0), |(a, r), c| match c.tag() {
            ChangeTag::Insert => (a + 1, r),
            ChangeTag::Delete => (a, r + 1),
            ChangeTag::Equal => (a, r),
        })
}

/// Files whose state differs from `base`, by path. A file that was clean at `base` is compared
/// with HEAD; one dirty then, with its state then. Created and deleted files are included.
/// Also returns the snapshot it took, which can start the next turn.
pub async fn since(base: &Snapshot, dir: &Path) -> (Vec<TurnFile>, Option<Snapshot>) {
    let Some(now) = snapshot(dir).await else {
        return (Vec::new(), None);
    };
    // A file dirty at the start and clean now (committed, reverted, or created and removed) is
    // not in `now`: what it holds is on disk.
    let paths: BTreeSet<&PathBuf> = now.files.keys().chain(base.files.keys()).collect();
    let mut out = Vec::new();
    for path in paths {
        let new_state = match now.files.get(path) {
            Some(state) => state.clone(),
            None => read_state(path),
        };
        let old_state = match base.files.get(path) {
            Some(state) => state.clone(),
            None => committed(&base.top, path).await,
        };
        // Two unreadable states cannot be told apart, except for a file that was clean at the
        // start: it is dirty now, so it changed.
        let hidden_change = old_state == FileState::Unreadable
            && new_state == FileState::Unreadable
            && !base.files.contains_key(path);
        if old_state == new_state && !hidden_change {
            continue;
        }
        let (added, removed) = count(old_state.text(), new_state.text());
        out.push(TurnFile {
            path: path.clone(),
            added,
            removed,
            old: old_state.text().to_string(),
            new: new_state.text().to_string(),
            old_state,
            new_state,
        });
    }
    (out, Some(now))
}

/// What a rewind does to one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RewindAction {
    /// Write the earlier text back.
    Restore,
    /// A file the turns created.
    Delete,
    /// A file the turns deleted.
    Recreate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewindEntry {
    pub path: PathBuf,
    pub action: RewindAction,
    /// What the file holds after the rewind.
    pub target: FileState,
    /// The file changed outside these turns (an editor, another session): it is overwritten too.
    pub external_edit: bool,
}

/// Everything a rewind touches; any other file in the working tree is left alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RewindPlan {
    pub entries: Vec<RewindEntry>,
    /// Files that were binary or too big before the turns: they cannot be put back.
    pub skipped_unreadable: Vec<PathBuf>,
}

impl RewindPlan {
    pub fn external_edits(&self) -> BTreeSet<&Path> {
        self.entries
            .iter()
            .filter(|e| e.external_edit)
            .map(|e| e.path.as_path())
            .collect()
    }
}

/// Plans putting every file the `turns` touched back as it was before the oldest of them.
/// `turns` run newest first. Each file is stepped back one turn at a time: a state that is not
/// what the turn left means something else edited the file in between, and it is flagged rather
/// than silently kept. `current` reads the disk.
pub fn plan_rewind(turns: &[&TurnChanges], current: impl Fn(&Path) -> FileState) -> RewindPlan {
    let paths: BTreeSet<&Path> = turns
        .iter()
        .flat_map(|t| t.files.iter().map(|f| f.path.as_path()))
        .collect();
    let mut plan = RewindPlan::default();
    for path in paths {
        let now = current(path);
        let mut expected = now.clone();
        let mut external_edit = false;
        for file in turns
            .iter()
            .filter_map(|t| t.files.iter().find(|f| f.path == path))
        {
            if expected != file.new_state {
                external_edit = true;
            }
            expected = file.old_state.clone();
        }
        let target = expected;
        if target == FileState::Unreadable {
            plan.skipped_unreadable.push(path.to_path_buf());
            continue;
        }
        if target == now {
            continue;
        }
        let action = match (&target, &now) {
            (FileState::Missing, _) => RewindAction::Delete,
            (_, FileState::Missing) => RewindAction::Recreate,
            _ => RewindAction::Restore,
        };
        plan.entries.push(RewindEntry {
            path: path.to_path_buf(),
            action,
            target,
            external_edit,
        });
    }
    plan
}

/// What `apply_rewind` did: every file is tried, so a failure leaves the others restored.
#[derive(Debug, Default)]
pub struct RewindReport {
    pub restored: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
}

/// Writes the plan to disk (blocking: run off the UI thread).
pub fn apply_rewind(plan: &RewindPlan) -> RewindReport {
    let mut report = RewindReport::default();
    for entry in &plan.entries {
        let done = match &entry.target {
            FileState::Missing => match std::fs::remove_file(&entry.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
            FileState::Text(text) => entry
                .path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&entry.path, text)),
            FileState::Unreadable => continue,
        };
        match done {
            Ok(()) => report.restored.push(entry.path.clone()),
            Err(e) => report.failed.push((entry.path.clone(), e.to_string())),
        }
    }
    report
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .stdout(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    #[tokio::test]
    async fn a_turn_lists_edited_new_and_already_dirty_files_but_not_untouched_ones() {
        let dir = std::env::temp_dir().join(format!("xade-turn-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        git(&dir, &["init", "-q"]);
        for f in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(dir.join(f), "one\ntwo\n").unwrap();
        }
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-qm", "init"]);
        // Dirty before the turn: only a change during it counts.
        std::fs::write(dir.join("b.txt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(dir.join("c.txt"), "one\ntwo\nbefore\n").unwrap();
        let base = snapshot(&dir).await.expect("a repo");

        std::fs::write(dir.join("a.txt"), "one\nTWO\n").unwrap();
        std::fs::write(dir.join("c.txt"), "one\ntwo\nbefore\nafter\n").unwrap();
        std::fs::write(dir.join("new.txt"), "x\ny\nz\n").unwrap();
        let files = since(&base, &dir).await.0;
        let _ = std::fs::remove_dir_all(&dir);

        let got: Vec<_> = files
            .iter()
            .map(|f| {
                (
                    f.path.file_name().unwrap().to_str().unwrap(),
                    f.added,
                    f.removed,
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![("a.txt", 1, 1), ("c.txt", 1, 0), ("new.txt", 3, 0)]
        );
    }

    #[tokio::test]
    async fn a_workspace_inside_a_bigger_repo_lists_only_its_own_files() {
        let dir = std::env::temp_dir().join(format!("xade-turn-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("sub_a")).unwrap();
        std::fs::create_dir_all(dir.join("sub_b")).unwrap();
        let dir = dir.canonicalize().unwrap();
        git(&dir, &["init", "-q"]);
        for f in ["sub_a/a.txt", "sub_b/b.txt"] {
            std::fs::write(dir.join(f), "one\n").unwrap();
        }
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-qm", "init"]);
        let base = snapshot(&dir.join("sub_a")).await.expect("a repo");

        std::fs::write(dir.join("sub_a/a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(dir.join("sub_b/b.txt"), "one\ntwo\n").unwrap();
        let files = since(&base, &dir.join("sub_a")).await.0;
        let _ = std::fs::remove_dir_all(&dir);

        let got: Vec<_> = files
            .iter()
            .map(|f| f.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(got, ["a.txt"]);
    }

    #[tokio::test]
    async fn the_snapshot_since_returns_starts_the_next_turn_without_double_counting() {
        let dir = repo(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
        let base = snapshot(&dir).await.unwrap();
        std::fs::write(dir.join("a.txt"), "a1\n").unwrap();
        let (first, next) = since(&base, &dir).await;
        assert_eq!(first.len(), 1);
        // The next turn begins where the first ended: only b.txt is its edit.
        std::fs::write(dir.join("b.txt"), "b1\n").unwrap();
        let (second, _) = since(&next.unwrap(), &dir).await;
        let names: Vec<_> = second
            .iter()
            .map(|f| f.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names, ["b.txt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn outside_a_repo_there_is_no_snapshot() {
        let dir = std::env::temp_dir().join(format!("xade-turn-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(snapshot(&dir).await.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A repo with `files` committed, and its canonical path.
    fn repo(files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xade-turn-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        git(&dir, &["init", "-q"]);
        for (name, text) in files {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-qm", "init"]);
        dir
    }

    /// What `edit` changed in the working tree, as a turn.
    async fn turn(dir: &Path, edit: impl FnOnce()) -> TurnChanges {
        let base = snapshot(dir).await.expect("a repo");
        edit();
        TurnChanges {
            prompt_id: Some(uuid::Uuid::new_v4()),
            files: since(&base, dir).await.0,
            ..Default::default()
        }
    }

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap()
    }

    fn rewind_to(dir: &Path, newest_first: &[&TurnChanges]) -> RewindPlan {
        let plan = plan_rewind(newest_first, read_state);
        let report = apply_rewind(&plan);
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        let _ = dir;
        plan
    }

    #[tokio::test]
    async fn rewinding_turn_by_turn_or_all_at_once_restores_each_earlier_state() {
        let dir = repo(&[("a.txt", "base\n")]);
        let t1 = turn(&dir, || std::fs::write(dir.join("a.txt"), "1+1\n").unwrap()).await;
        let t2 = turn(&dir, || std::fs::write(dir.join("a.txt"), "2+2\n").unwrap()).await;
        let t3 = turn(&dir, || std::fs::write(dir.join("a.txt"), "3+3\n").unwrap()).await;

        // From the latest back, one at a time.
        let plan = rewind_to(&dir, &[&t3]);
        assert_eq!(plan.entries.len(), 1);
        assert!(!plan.entries[0].external_edit);
        assert_eq!(read(&dir, "a.txt"), "2+2\n");
        rewind_to(&dir, &[&t2]);
        assert_eq!(read(&dir, "a.txt"), "1+1\n");

        // Straight from the latest to before the first.
        std::fs::write(dir.join("a.txt"), "3+3\n").unwrap();
        let plan = rewind_to(&dir, &[&t3, &t2, &t1]);
        assert!(!plan.entries[0].external_edit);
        assert_eq!(read(&dir, "a.txt"), "base\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_rewind_leaves_files_the_turns_never_touched_alone() {
        let dir = repo(&[("a.txt", "a\n"), ("mine.txt", "m\n")]);
        std::fs::write(dir.join("mine.txt"), "m, edited by me\n").unwrap();
        std::fs::write(dir.join("scratch.txt"), "notes\n").unwrap();
        let t = turn(&dir, || std::fs::write(dir.join("a.txt"), "a2\n").unwrap()).await;

        let plan = rewind_to(&dir, &[&t]);
        assert_eq!(
            plan.entries
                .iter()
                .map(|e| e.path.clone())
                .collect::<Vec<_>>(),
            [dir.join("a.txt")]
        );
        assert_eq!(read(&dir, "a.txt"), "a\n");
        assert_eq!(read(&dir, "mine.txt"), "m, edited by me\n");
        assert_eq!(read(&dir, "scratch.txt"), "notes\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn created_files_are_removed_and_deleted_ones_come_back() {
        let dir = repo(&[("keep.txt", "k\n"), ("sub/gone.txt", "bye\n")]);
        let t = turn(&dir, || {
            std::fs::write(dir.join("new.txt"), "fresh\n").unwrap();
            std::fs::remove_dir_all(dir.join("sub")).unwrap();
        })
        .await;
        let actions: Vec<_> = t
            .files
            .iter()
            .map(|f| {
                (
                    f.path.strip_prefix(&dir).unwrap().to_owned(),
                    f.old_state.clone(),
                    f.new_state.clone(),
                )
            })
            .collect();
        assert_eq!(
            actions,
            [
                (
                    PathBuf::from("new.txt"),
                    FileState::Missing,
                    FileState::Text("fresh\n".into())
                ),
                (
                    PathBuf::from("sub/gone.txt"),
                    FileState::Text("bye\n".into()),
                    FileState::Missing
                ),
            ],
            "a deleted folder is not an entry of its own"
        );

        let plan = rewind_to(&dir, &[&t]);
        let kinds: Vec<_> = plan.entries.iter().map(|e| e.action).collect();
        assert_eq!(kinds, [RewindAction::Delete, RewindAction::Recreate]);
        assert!(!dir.join("new.txt").exists());
        assert_eq!(read(&dir, "sub/gone.txt"), "bye\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_empty_committed_file_is_restored_empty_not_deleted() {
        let dir = repo(&[("empty.txt", "")]);
        let t = turn(&dir, || {
            std::fs::write(dir.join("empty.txt"), "filled\n").unwrap();
            std::fs::write(dir.join("created_empty.txt"), "").unwrap();
        })
        .await;
        let state = |name: &str| {
            t.files
                .iter()
                .find(|f| f.path.ends_with(name))
                .map(|f| f.old_state.clone())
        };
        assert_eq!(state("empty.txt"), Some(FileState::Text(String::new())));
        assert_eq!(state("created_empty.txt"), Some(FileState::Missing));

        rewind_to(&dir, &[&t]);
        assert_eq!(read(&dir, "empty.txt"), "");
        assert!(!dir.join("created_empty.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn edits_made_outside_the_turns_are_flagged_but_still_rewound() {
        let dir = repo(&[("a.txt", "base\n"), ("b.txt", "b\n")]);
        let t1 = turn(&dir, || {
            std::fs::write(dir.join("a.txt"), "one\n").unwrap();
            std::fs::write(dir.join("b.txt"), "b1\n").unwrap();
        })
        .await;
        // Between the turns the user edits a.txt by hand.
        std::fs::write(dir.join("a.txt"), "by hand\n").unwrap();
        let t2 = turn(&dir, || std::fs::write(dir.join("a.txt"), "two\n").unwrap()).await;
        // And after the last turn, b.txt.
        std::fs::write(dir.join("b.txt"), "also by hand\n").unwrap();

        let plan = plan_rewind(&[&t2, &t1], read_state);
        let flagged: Vec<_> = plan
            .entries
            .iter()
            .map(|e| {
                (
                    e.path.file_name().unwrap().to_str().unwrap(),
                    e.external_edit,
                )
            })
            .collect();
        assert_eq!(flagged, [("a.txt", true), ("b.txt", true)]);
        // Applying still puts both back to before the first turn.
        apply_rewind(&plan);
        assert_eq!(read(&dir, "a.txt"), "base\n");
        assert_eq!(read(&dir, "b.txt"), "b\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn files_that_cannot_be_read_are_listed_never_silently_skipped() {
        let dir = repo(&[("text.txt", "t\n")]);
        std::fs::write(dir.join("blob.bin"), [0xff, 0xfe, 0x00]).unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-qm", "blob"]);
        let t = turn(&dir, || {
            std::fs::write(dir.join("blob.bin"), [0xfe, 0xff, 0x01]).unwrap();
            std::fs::write(dir.join("text.txt"), "t2\n").unwrap();
        })
        .await;

        let plan = rewind_to(&dir, &[&t]);
        assert_eq!(plan.skipped_unreadable, [dir.join("blob.bin")]);
        assert_eq!(read(&dir, "text.txt"), "t\n");
        assert_eq!(
            std::fs::read(dir.join("blob.bin")).unwrap(),
            [0xfe, 0xff, 0x01]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn applying_collects_every_failure_and_still_restores_the_rest() {
        let dir = std::env::temp_dir().join(format!("xade-turn-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // A file where a folder is needed: that entry fails, the other does not.
        std::fs::write(dir.join("blocker"), "x").unwrap();
        let entry = |path: PathBuf, text: &str| RewindEntry {
            path,
            action: RewindAction::Restore,
            target: FileState::Text(text.into()),
            external_edit: false,
        };
        let plan = RewindPlan {
            entries: vec![
                entry(dir.join("blocker/inner.txt"), "no"),
                entry(dir.join("ok.txt"), "yes"),
            ],
            skipped_unreadable: Vec::new(),
        };
        let report = apply_rewind(&plan);
        assert_eq!(report.restored, [dir.join("ok.txt")]);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(read(&dir, "ok.txt"), "yes");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
