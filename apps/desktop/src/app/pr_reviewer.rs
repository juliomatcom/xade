//! PR Reviewer host. The view (`windows::pr_reviewer`) only draws; this owns the runs, drops
//! stale results and answers what the user asked for.

mod calls;

use tokio::task::JoinHandle;

use super::*;
use crate::windows::pr_reviewer_window::{PrAction, PrReviewerWindowVm};
use crate::workspace::diff::model::DiffData;
use crate::workspace::pr_reviewer::{source, BranchList, CompareSpec, Review, ReviewError};

/// The running review and branch listing; a new run, a repo switch or closing the window aborts
/// the old one, and with it its git processes.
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
    /// Opens (or focuses) the PR Reviewer window on its first repo.
    pub fn open_pr_reviewer(&mut self) {
        self.pr_reviewer_window
            .get_or_insert_with(PrReviewerWindowVm::default);
        self.focus(WindowKind::PrReviewer);
    }

    /// Restores the window from the saved layout: blank, with nothing run until the user asks, so
    /// a restart never costs a git call or a fetch.
    pub fn open_pr_reviewer_restored(&mut self) {
        self.pr_reviewer_window
            .get_or_insert_with(PrReviewerWindowVm::restored);
        self.focus(WindowKind::PrReviewer);
    }

    pub fn close_pr_reviewer_window(&mut self) {
        self.pr_reviewer_window = None;
        self.pr_tasks.abort();
        self.drop_window(WindowKind::PrReviewer);
    }

    /// Reviews `spec` over `dir`; the answer arrives as `UiMsg::PrReviewResult`.
    pub fn start_pr_review(&mut self, dir: PathBuf, spec: CompareSpec) {
        let Some(w) = self.pr_reviewer_window.as_mut() else {
            return;
        };
        let gen = w.review.start(&spec);
        // The old tasks go first: their git processes and model turns die with them.
        self.pr_tasks.abort_review();
        self.pr_tasks.abort_ai();
        let bridge = self.bridge.clone();
        self.pr_tasks.review = Some(self.rt.spawn(async move {
            let result = source::review(&dir, spec).await;
            bridge.send(UiMsg::PrReviewResult { gen, result });
        }));
    }

    /// Loads one file's diff of the review on screen; the answer arrives as `UiMsg::PrDiffResult`.
    /// It is not tracked: a diff is cheap, and a stale answer is dropped by its generation.
    fn load_pr_diff(&mut self, path: String) {
        let Some(w) = self.pr_reviewer_window.as_ref() else {
            return;
        };
        let Some(review) = w.review.review.as_ref() else {
            return;
        };
        let (gen, diffs) = (w.review.gen, review.diffs.clone());
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let result = diffs.load_diff(&path).await;
            bridge.send(UiMsg::PrDiffResult { gen, path, result });
        });
    }

    /// Opens a file of the review in the editor.
    fn open_pr_file(&mut self, path: String, line: Option<usize>) {
        let Some(root) = self
            .pr_reviewer_window
            .as_ref()
            .and_then(|w| w.review.review.as_ref())
            .map(|r| r.repo_root.clone())
        else {
            return;
        };
        self.open_path_at(root.join(path), line);
    }

    pub(super) fn on_pr_diff_result(
        &mut self,
        gen: u64,
        path: String,
        result: Result<DiffData, String>,
    ) {
        if let Some(w) = self.pr_reviewer_window.as_mut() {
            w.review.finish_diff(gen, &path, result);
        }
    }

    /// Lists the branches of `dir` for the source picker.
    pub fn refresh_pr_branches(&mut self, dir: PathBuf, fetch: bool) {
        self.pr_tasks.abort_branches();
        let gen = self.pr_tasks.branch_gen;
        let bridge = self.bridge.clone();
        self.pr_tasks.branches = Some(self.rt.spawn(async move {
            let branches = source::list_branches(&dir, fetch).await.unwrap_or_default();
            bridge.send(UiMsg::PrReviewBranches { gen, branches });
        }));
    }

    pub(super) fn on_pr_review_result(&mut self, gen: u64, result: Result<Review, ReviewError>) {
        let Some(w) = self.pr_reviewer_window.as_mut() else {
            return;
        };
        if w.review.finish(gen, result) {
            // A call begun while the run loaded asked about the review it replaces.
            self.pr_tasks.abort_ai();
        }
    }

    /// Sends the approval the user confirmed, from the folder of the review on screen. Only the
    /// PR the window shows, and only after the view's confirm step, is ever approved.
    fn approve_pr(&mut self, url: String) {
        let Some(dir) = self
            .pr_reviewer_window
            .as_ref()
            .filter(|w| w.review.approvable() == Some(url.as_str()))
            .and_then(|w| w.review.review.as_ref())
            .map(|r| r.analyzed_dir.clone())
        else {
            return;
        };
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let result = source::approve_pr(&dir, &url).await;
            bridge.send(UiMsg::PrApproved { url, result });
        });
    }

    pub(super) fn on_pr_approved(&mut self, url: &str, result: Result<(), ReviewError>) {
        if let Some(w) = self.pr_reviewer_window.as_mut() {
            let result = result.map_err(|e| crate::windows::pr_reviewer::approval_error_text(&e));
            w.review.finish_approval(url, result);
        }
    }

    pub(super) fn on_pr_review_branches(&mut self, gen: u64, branches: BranchList) {
        if gen != self.pr_tasks.branch_gen {
            return;
        }
        if let Some(w) = self.pr_reviewer_window.as_mut() {
            w.review.set_branches(branches);
        }
    }

    /// What the PR Reviewer window asked for.
    pub fn run_pr_reviewer_action(&mut self, action: PrAction) {
        match action {
            PrAction::Scan(id) => self.start_git_scan(id),
            PrAction::UseRepo(repo) => {
                // Another repo's run must not land on this one; the same repo keeps its own.
                if let Some(w) = self.pr_reviewer_window.as_mut() {
                    if w.show_repo(repo) {
                        self.pr_tasks.abort();
                    }
                }
            }
            PrAction::Analyze { repo, spec } => self.start_pr_review(repo, spec),
            PrAction::RefreshBranches { repo, fetch } => self.refresh_pr_branches(repo, fetch),
            PrAction::LoadDiff(path) => self.load_pr_diff(path),
            PrAction::OpenEditor { path, line } => self.open_pr_file(path, line),
            PrAction::PickAi { job, provider } => self.open_pr_ai_modal(job, provider),
            PrAction::RunAi(job) => {
                let choice = self
                    .pr_reviewer_window
                    .as_ref()
                    .and_then(|w| w.review.ai.choice.clone());
                if let Some(choice) = choice {
                    self.run_pr_ai(job, choice);
                }
            }
            PrAction::CancelAi => self.cancel_pr_ai(),
            PrAction::AskInChat(prompt) => self.pr_ask_in_chat(&prompt),
            PrAction::ApprovePr(url) => self.approve_pr(url),
        }
    }
}
