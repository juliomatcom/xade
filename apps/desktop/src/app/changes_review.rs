//! Changes Review host. The view (`windows::changes_review`) only draws; this owns the runs, drops
//! stale results and answers what the user asked for.

mod calls;

use tokio::task::JoinHandle;

use super::*;
use crate::windows::changes_review_window::{ChangesReviewId, ChangesReviewWindowVm, PrAction};
use crate::workspace::changes_review::source::LineComment;
use crate::workspace::changes_review::{source, BranchList, CompareSpec, Review, ReviewError};
use crate::workspace::diff::model::DiffData;

/// The running review and branch listing of one window; a new run, a repo switch or closing the
/// window aborts the old one, and with it its git processes.
#[derive(Default)]
pub struct PrTasks {
    review: Option<JoinHandle<()>>,
    branches: Option<JoinHandle<()>>,
    /// The AI triage and the AI file reviews; aborting them drops their pending answers, which
    /// stops the turns.
    triage: Option<JoinHandle<()>>,
    files: Vec<JoinHandle<()>>,
    /// The branch listing asked for last; an older answer is dropped.
    branch_gen: u64,
}

impl PrTasks {
    fn abort_review(&mut self) {
        if let Some(old) = self.review.take() {
            old.abort();
        }
    }

    fn abort_branches(&mut self) {
        self.branch_gen = self.branch_gen.wrapping_add(1);
        if let Some(old) = self.branches.take() {
            old.abort();
        }
    }

    fn abort(&mut self) {
        self.abort_review();
        self.abort_branches();
        self.abort_ai();
    }
}

impl App {
    /// Opens a new Changes Review window on its first repo; each window keeps its own review, so
    /// several can be open at once.
    pub fn open_changes_review(&mut self) {
        self.add_changes_review(ChangesReviewWindowVm::default());
    }

    /// Restores a window from the saved layout: blank, with nothing run until the user asks, so
    /// a restart never costs a git call or a fetch.
    pub fn open_changes_review_restored(&mut self) {
        self.add_changes_review(ChangesReviewWindowVm::restored());
    }

    fn add_changes_review(&mut self, vm: ChangesReviewWindowVm) {
        let id = ChangesReviewId(self.next_changes_review);
        self.next_changes_review += 1;
        self.changes_review_windows.insert(id, vm);
        self.focus(WindowKind::ChangesReview(id));
    }

    pub fn close_changes_review_window(&mut self, id: ChangesReviewId) {
        self.changes_review_windows.remove(&id);
        if let Some(mut tasks) = self.pr_tasks.remove(&id) {
            tasks.abort();
        }
        if self.pr_ai_modal.as_ref().is_some_and(|m| m.window == id) {
            self.pr_ai_modal = None;
        }
        self.drop_window(WindowKind::ChangesReview(id));
    }

    /// Reviews `spec` over `dir` for window `id`; the answer arrives as `UiMsg::PrReviewResult`.
    pub fn start_pr_review(&mut self, id: ChangesReviewId, dir: PathBuf, spec: CompareSpec) {
        let Some(w) = self.changes_review_windows.get_mut(&id) else {
            return;
        };
        let gen = w.review.start(&spec);
        // The old tasks go first: their git processes and model turns die with them.
        let tasks = self.pr_tasks.entry(id).or_default();
        tasks.abort_review();
        tasks.abort_ai();
        let bridge = self.bridge.clone();
        tasks.review = Some(self.rt.spawn(async move {
            let result = source::review(&dir, spec).await;
            bridge.send(UiMsg::PrReviewResult { id, gen, result });
        }));
    }

    /// Loads one file's diff of the review on screen; the answer arrives as `UiMsg::PrDiffResult`.
    /// It is not tracked: a diff is cheap, and a stale answer is dropped by its generation.
    fn load_pr_diff(&mut self, id: ChangesReviewId, path: String) {
        let Some(w) = self.changes_review_windows.get(&id) else {
            return;
        };
        let Some(review) = w.review.review.as_ref() else {
            return;
        };
        let (gen, diffs) = (w.review.gen, review.diffs.clone());
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let result = diffs.load_diff(&path).await;
            bridge.send(UiMsg::PrDiffResult {
                id,
                gen,
                path,
                result,
            });
        });
    }

    /// Opens a file of the review in the editor.
    fn open_pr_file(&mut self, id: ChangesReviewId, path: String, line: Option<usize>) {
        let Some(root) = self
            .changes_review_windows
            .get(&id)
            .and_then(|w| w.review.review.as_ref())
            .map(|r| r.repo_root.clone())
        else {
            return;
        };
        self.open_path_at(root.join(path), line);
    }

    pub(super) fn on_pr_diff_result(
        &mut self,
        id: ChangesReviewId,
        gen: u64,
        path: String,
        result: Result<DiffData, String>,
    ) {
        if let Some(w) = self.changes_review_windows.get_mut(&id) {
            w.review.finish_diff(gen, &path, result);
        }
    }

    /// Lists the branches of `dir` for the source picker of window `id`.
    pub fn refresh_pr_branches(&mut self, id: ChangesReviewId, dir: PathBuf, fetch: bool) {
        let tasks = self.pr_tasks.entry(id).or_default();
        tasks.abort_branches();
        let gen = tasks.branch_gen;
        let bridge = self.bridge.clone();
        tasks.branches = Some(self.rt.spawn(async move {
            let branches = source::list_branches(&dir, fetch).await.unwrap_or_default();
            bridge.send(UiMsg::PrReviewBranches { id, gen, branches });
        }));
    }

    pub(super) fn on_pr_review_result(
        &mut self,
        id: ChangesReviewId,
        gen: u64,
        result: Result<Review, ReviewError>,
    ) {
        let Some(w) = self.changes_review_windows.get_mut(&id) else {
            return;
        };
        if w.review.finish(gen, result) {
            // A call begun while the run loaded asked about the review it replaces.
            if let Some(tasks) = self.pr_tasks.get_mut(&id) {
                tasks.abort_ai();
            }
        }
    }

    /// Sends the approval the user confirmed, from the folder of the review on screen. Only the
    /// PR the window shows, and only after the view's confirm step, is ever approved.
    fn approve_pr(&mut self, id: ChangesReviewId, url: String) {
        let Some(dir) = self
            .changes_review_windows
            .get(&id)
            .filter(|w| w.review.approvable() == Some(url.as_str()))
            .and_then(|w| w.review.review.as_ref())
            .map(|r| r.analyzed_dir.clone())
        else {
            return;
        };
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let result = source::approve_pr(&dir, &url).await;
            bridge.send(UiMsg::PrApproved { id, url, result });
        });
    }

    /// Posts the comment the user confirmed in the popup, from the folder of the review on screen.
    /// Only on the PR and head commit the window shows is a comment ever posted.
    fn post_pr_comment(&mut self, id: ChangesReviewId, comment: LineComment) {
        let Some(dir) = self
            .changes_review_windows
            .get(&id)
            .and_then(|w| w.review.review.as_ref())
            .filter(|r| r.pr_url == comment.url && r.pr_head == comment.head)
            .map(|r| r.analyzed_dir.clone())
        else {
            return;
        };
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let result = source::post_line_comment(&dir, &comment).await;
            bridge.send(UiMsg::PrCommentPosted {
                id,
                url: comment.url,
                path: comment.path,
                line: comment.line,
                result,
            });
        });
    }

    pub(super) fn on_pr_comment_posted(
        &mut self,
        id: ChangesReviewId,
        url: &str,
        path: &str,
        line: usize,
        result: Result<(), ReviewError>,
    ) {
        if let Some(w) = self.changes_review_windows.get_mut(&id) {
            let result =
                result.map_err(|e| crate::windows::changes_review::approval_error_text(&e));
            w.review.finish_comment(url, path, line, result);
        }
    }

    pub(super) fn on_pr_approved(
        &mut self,
        id: ChangesReviewId,
        url: &str,
        result: Result<(), ReviewError>,
    ) {
        if let Some(w) = self.changes_review_windows.get_mut(&id) {
            let result =
                result.map_err(|e| crate::windows::changes_review::approval_error_text(&e));
            w.review.finish_approval(url, result);
        }
    }

    pub(super) fn on_pr_review_branches(
        &mut self,
        id: ChangesReviewId,
        gen: u64,
        branches: BranchList,
    ) {
        if self.pr_tasks.get(&id).map(|t| t.branch_gen) != Some(gen) {
            return;
        }
        if let Some(w) = self.changes_review_windows.get_mut(&id) {
            w.review.set_branches(branches);
        }
    }

    /// What Changes Review window `id` asked for.
    pub fn run_changes_review_action(&mut self, id: ChangesReviewId, action: PrAction) {
        match action {
            PrAction::Scan(ws) => self.start_git_scan(ws),
            PrAction::UseRepo(repo) => {
                // Another repo's run must not land on this one; the same repo keeps its own.
                if let Some(w) = self.changes_review_windows.get_mut(&id) {
                    if w.show_repo(repo) {
                        if let Some(tasks) = self.pr_tasks.get_mut(&id) {
                            tasks.abort();
                        }
                    }
                }
            }
            PrAction::Analyze { repo, spec } => self.start_pr_review(id, repo, spec),
            PrAction::RefreshBranches { repo, fetch } => {
                self.refresh_pr_branches(id, repo, fetch);
            }
            PrAction::LoadDiff(path) => self.load_pr_diff(id, path),
            PrAction::OpenEditor { path, line } => self.open_pr_file(id, path, line),
            PrAction::PickAi { job, provider } => self.open_pr_ai_modal(id, job, provider),
            PrAction::RunAi(job) => {
                let choice = self
                    .changes_review_windows
                    .get(&id)
                    .and_then(|w| w.review.ai.choice.clone());
                if let Some(choice) = choice {
                    self.run_pr_ai(id, job, choice);
                }
            }
            PrAction::CancelAi => self.cancel_pr_ai(id),
            PrAction::AskInChat(prompt) => self.pr_ask_in_chat(&prompt),
            PrAction::ApprovePr(url) => self.approve_pr(id, url),
            PrAction::PostComment(comment) => self.post_pr_comment(id, comment),
        }
    }
}
