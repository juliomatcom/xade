//! What the Changes Review view remembers: the run, the picker, the selection, the review progress and
//! the sizes of its panes. The host drives `start` / `finish` / `finish_diff`; nothing here does I/O.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use egui::{Rect, Vec2};
use xade_core::{Effort, ProviderId};

use crate::workspace::changes_review::ai::{self, FileVerdict, Summary, Triage};
use crate::workspace::changes_review::source::LineComment;
use crate::workspace::changes_review::treemap::{self, Layout};
use crate::workspace::changes_review::{
    BranchList, CompareSpec, PrState, Review, ReviewError, ReviewFile, Risk,
};
use crate::workspace::diff::model::DiffData;

/// How many loaded diffs stay in memory.
const DIFF_CACHE: usize = 8;

/// What the picker compares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceMode {
    #[default]
    WorkingTree,
    Refs,
    GitHubPr,
}

/// What a tile's fill says.
/// The user's approval of the PR on screen: asked, confirmed, sent, and how it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Approval {
    #[default]
    Idle,
    /// Approve was pressed once; it sends only after a second, explicit click.
    Confirm,
    Running,
    Done,
    Failed(String),
}

/// A comment the user is writing about one finding, to post on the PR's diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentDraft {
    pub path: String,
    pub line: usize,
    /// The finding it started from, which tells the finding apart once the comment is posted.
    pub finding: String,
    /// What will be posted; the user edits it first.
    pub text: String,
    pub phase: CommentPhase,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommentPhase {
    Editing,
    Sending,
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorMode {
    #[default]
    Change,
    Risk,
}

/// A file's diff, as far as it got.
pub enum DiffEntry {
    Loading,
    Ready(DiffData),
    Failed(String),
}

/// The model a window's AI reviews run on, as last picked in its dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiChoice {
    pub provider: ProviderId,
    pub model_id: String,
    pub effort: Effort,
}

/// Who gave a verdict: the provider and the model.
pub type Reviewer = (ProviderId, String);

/// How far a batch of AI calls has come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

/// A line of the file's diff the user picked in a finding; the diff scrolls to it once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Focus {
    pub path: String,
    pub line: usize,
    pub scroll: bool,
}

/// What the AI review of the current analysis holds and is doing. In memory only.
#[derive(Default)]
pub struct AiState {
    /// Bumped by every cancel and every new analysis; an answer of an older epoch is dropped.
    pub epoch: u64,
    /// The model to reuse for file reviews; kept across analyses.
    pub choice: Option<AiChoice>,
    /// The triage, while its batches are in flight.
    pub triage: Option<Progress>,
    /// How many batches of the last triage failed, of how many, and why the last one did.
    pub triage_failed: Option<(usize, usize, String)>,
    /// File reviews in flight (queued ones included).
    pub running: BTreeSet<String>,
    /// Why a file's last review gave nothing.
    pub errors: BTreeMap<String, String>,
    /// Files with a full review of their own: a triage answer never replaces it.
    deep: BTreeSet<String>,
    pub reviewers: BTreeMap<String, Reviewer>,
    /// `Copy as Markdown` shows "Copied" until this time (egui seconds).
    pub copied_until: f64,
}

impl AiState {
    /// Whether a triage is going.
    pub fn batch_running(&self) -> bool {
        self.triage.is_some()
    }

    /// The model asked for something new: the old epoch's answers are dropped, nothing runs.
    fn stop(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.triage = None;
        self.running.clear();
    }

    fn forget_answers(&mut self) {
        self.triage_failed = None;
        self.errors.clear();
        self.deep.clear();
        self.reviewers.clear();
    }
}

/// The treemap for one review and pane size, so it is laid out when one of them changes and not
/// every frame.
struct LayoutCache {
    key: (u64, u32, u32),
    layout: Arc<Layout>,
}

#[derive(Default)]
pub struct ChangesReviewState {
    /// Bumped by every `start`; a result of an older one is dropped.
    pub gen: u64,
    pub loading: bool,
    pub error: Option<ReviewError>,
    pub review: Option<Review>,
    pub mode: SourceMode,
    pub base_ref: String,
    pub head_ref: String,
    pub pr_input: String,
    pub branches: Vec<String>,
    /// What the last run compared: the reviewed marks are kept while it stays the same.
    source: Option<CompareSpec>,
    pub selected: Option<String>,
    pub reviewed: BTreeSet<String>,
    pub color_mode: ColorMode,
    pub show_hidden: bool,
    /// Width of the file panel and height of its review block, when the user dragged them; `None`
    /// is the default size. Kept for the session, not saved.
    pub split_x: Option<f32>,
    pub split_y: Option<f32>,
    /// Where the user's approval of the PR stands.
    pub approval: Approval,
    /// Height of the banner under the stats row, when the user dragged its bottom border.
    pub banner_h: Option<f32>,
    /// The comment being written, while its popup is open.
    pub comment: Option<CommentDraft>,
    /// The findings (path, line, text) already posted as comments on this PR.
    posted: HashSet<(String, usize, String)>,
    /// The last few loaded diffs, oldest first.
    diffs: Vec<(String, DiffEntry)>,
    layout: Option<LayoutCache>,
    /// The model's answers, by path. Empty until the AI review runs.
    pub verdicts: BTreeMap<String, FileVerdict>,
    pub summary: Option<Summary>,
    pub ai: AiState,
    /// The finding the user picked, so the diff shows its line.
    pub focus: Option<Focus>,
}

impl ChangesReviewState {
    /// Back to a blank view (another repo). The generation moves on, so a late answer of the old
    /// run (already queued) cannot match. The view's own settings stay.
    pub fn reset(&mut self) {
        let mut ai = AiState {
            epoch: self.ai.epoch,
            choice: self.ai.choice.take(),
            ..AiState::default()
        };
        ai.stop();
        *self = Self {
            gen: self.gen.wrapping_add(1),
            color_mode: self.color_mode,
            split_x: self.split_x,
            split_y: self.split_y,
            banner_h: self.banner_h,
            ai,
            ..Self::default()
        };
    }

    /// Marks a run of `spec` as started and returns its generation. Another source starts its
    /// review progress over; the diffs belong to the old run either way, and so do the AI calls
    /// in flight (the host stops them). The model's answers stay on screen until the result
    /// lands, and are dropped then.
    pub fn start(&mut self, spec: &CompareSpec) -> u64 {
        self.gen = self.gen.wrapping_add(1);
        self.loading = true;
        self.error = None;
        if self.source.as_ref() != Some(spec) {
            self.reviewed.clear();
            self.selected = None;
            self.source = Some(spec.clone());
            // Another source is another PR; analyzing the same one again keeps how its approval
            // stands (one that is sending still lands).
            self.approval = Approval::Idle;
            self.posted.clear();
        }
        // A comment being written belongs to the review it came from. One already sent still
        // lands on GitHub; its answer is dropped here with the rest of the old run.
        self.comment = None;
        self.diffs.clear();
        self.layout = None;
        self.focus = None;
        self.ai.stop();
        self.gen
    }

    /// Takes the result of the run of generation `gen`; false when a newer one superseded it.
    pub fn finish(&mut self, gen: u64, result: Result<Review, ReviewError>) -> bool {
        if gen != self.gen {
            return false;
        }
        self.loading = false;
        match result {
            Ok(review) => {
                self.drop_answers();
                if self
                    .selected
                    .as_deref()
                    .is_some_and(|p| review.file(p).is_none())
                {
                    self.selected = None;
                }
                self.sync_approval(&review);
                self.review = Some(review);
                self.error = None;
            }
            Err(e) => {
                self.review = None;
                self.selected = None;
                self.error = Some(e);
                self.verdicts.clear();
                self.summary = None;
                self.ai.forget_answers();
            }
        }
        true
    }

    /// What `gh` said of the user's approval lands with the review: an approval already on the PR is
    /// shown as done, and one that was withdrawn is not kept. A send in flight, or an answer `gh`
    /// could not give, leaves it as it is.
    fn sync_approval(&mut self, review: &Review) {
        match review.pr_approved {
            Some(true) if self.approval != Approval::Running => self.approval = Approval::Done,
            Some(false) if self.approval == Approval::Done => self.approval = Approval::Idle,
            _ => {}
        }
    }

    /// A new review lands: the model's answers described the old one, and nothing but the content
    /// tells whether a file is still the same change (a rewrite can keep its line counts), so none
    /// survives. Anything still in flight is stopped, so a late answer of the old review is dropped.
    fn drop_answers(&mut self) {
        self.verdicts.clear();
        self.summary = None;
        self.ai.forget_answers();
        self.ai.stop();
    }

    /// Fills the branch pickers: the listing, and the default base and current branch when empty.
    pub fn set_branches(&mut self, list: BranchList) {
        let BranchList {
            branches,
            default_base,
            current,
        } = list;
        self.branches = branches;
        if self.base_ref.is_empty() {
            if let Some(base) = default_base {
                self.base_ref = base;
            }
        }
        if self.head_ref.is_empty() {
            if let Some(head) = current {
                self.head_ref = head;
            }
        }
    }

    /// The compare spec the source picker describes, when it is complete.
    pub fn spec(&self) -> Option<CompareSpec> {
        match self.mode {
            SourceMode::WorkingTree => Some(CompareSpec::WorkingTree),
            SourceMode::Refs => {
                let (base, head) = (self.base_ref.trim(), self.head_ref.trim());
                (!base.is_empty() && !head.is_empty()).then(|| CompareSpec::Refs {
                    base: base.to_string(),
                    head: head.to_string(),
                })
            }
            SourceMode::GitHubPr => {
                let pr = self.pr_input.trim();
                (!pr.is_empty()).then(|| CompareSpec::GitHubPr(pr.to_string()))
            }
        }
    }

    // ---- Review progress -------------------------------------------------------------------

    pub fn is_reviewed(&self, path: &str) -> bool {
        self.reviewed.contains(path)
    }

    pub fn toggle_reviewed(&mut self, path: &str) {
        if !self.reviewed.remove(path) {
            self.reviewed.insert(path.to_string());
        }
    }

    /// The link of the PR on screen when it can still be approved: open (or draft) and with a page.
    pub fn approvable(&self) -> Option<&str> {
        let r = self.review.as_ref()?;
        matches!(r.pr_state, Some(PrState::Open | PrState::Draft))
            .then_some(r.pr_url.as_str())
            .filter(|u| !u.is_empty())
    }

    /// The first click of Approve asks to confirm; a second one is what sends it. Returns the PR's
    /// link only for the confirmed one, and moves to `Running`.
    pub fn confirm_approval(&mut self) -> Option<String> {
        if self.approval != Approval::Confirm {
            return None;
        }
        let url = self.approvable()?.to_string();
        self.approval = Approval::Running;
        Some(url)
    }

    /// Takes the answer of the approval of `url`; false when it is not the PR on screen any more.
    pub fn finish_approval(&mut self, url: &str, result: Result<(), String>) -> bool {
        let same = self.review.as_ref().is_some_and(|r| r.pr_url == url);
        if !same || self.approval != Approval::Running {
            return false;
        }
        self.approval = match result {
            Ok(()) => Approval::Done,
            Err(why) => Approval::Failed(why),
        };
        true
    }

    /// Whether a comment can be posted on a line of the review on screen: it is a PR, with its
    /// page and its head commit.
    pub fn can_comment(&self) -> bool {
        self.review
            .as_ref()
            .is_some_and(|r| !r.pr_url.is_empty() && !r.pr_head.is_empty())
    }

    /// Whether the finding was already posted as a comment.
    pub fn is_posted(&self, path: &str, line: usize, finding: &str) -> bool {
        self.posted
            .contains(&(path.to_string(), line, finding.to_string()))
    }

    /// Opens the comment popup on a finding, with the finding's text to start from. One that is
    /// sending is left alone.
    pub fn open_comment(&mut self, path: &str, line: usize, finding: &str) {
        if !self.can_comment()
            || self
                .comment
                .as_ref()
                .is_some_and(|c| c.phase == CommentPhase::Sending)
        {
            return;
        }
        self.comment = Some(CommentDraft {
            path: path.to_string(),
            line,
            finding: finding.to_string(),
            text: finding.to_string(),
            phase: CommentPhase::Editing,
        });
    }

    /// Closes the popup, dropping the text; a comment that is sending cannot be taken back.
    pub fn close_comment(&mut self) {
        if self
            .comment
            .as_ref()
            .is_some_and(|c| c.phase != CommentPhase::Sending)
        {
            self.comment = None;
        }
    }

    /// The Post click: what to send, and the popup moves to `Sending`. Nothing for an empty text,
    /// or one already sending.
    pub fn send_comment(&mut self) -> Option<LineComment> {
        let r = self.review.as_ref()?;
        let draft = self.comment.as_mut()?;
        let body = draft.text.trim().to_string();
        if draft.phase == CommentPhase::Sending || body.is_empty() {
            return None;
        }
        let sent = LineComment {
            url: r.pr_url.clone(),
            head: r.pr_head.clone(),
            path: draft.path.clone(),
            line: draft.line,
            body,
        };
        draft.phase = CommentPhase::Sending;
        Some(sent)
    }

    /// Takes the answer of a comment: posted ends the popup and marks the finding, a failure keeps
    /// the text for another try. False when it is not the comment being sent any more.
    pub fn finish_comment(
        &mut self,
        url: &str,
        path: &str,
        line: usize,
        result: Result<(), String>,
    ) -> bool {
        let same_pr = self.review.as_ref().is_some_and(|r| r.pr_url == url);
        let Some(draft) = self.comment.as_mut().filter(|c| {
            same_pr && c.phase == CommentPhase::Sending && c.path == path && c.line == line
        }) else {
            return false;
        };
        match result {
            Ok(()) => {
                self.posted
                    .insert((draft.path.clone(), draft.line, draft.finding.clone()));
                self.comment = None;
            }
            Err(why) => draft.phase = CommentPhase::Failed(why),
        }
        true
    }

    /// The risk to show for `file`: the model's answer when there is one.
    pub fn risk_of(&self, file: &ReviewFile) -> Risk {
        ai::effective_risk(file, self.verdicts.get(&file.path))
    }

    /// Moves the selection to the next (`delta` 1) or previous (-1) file, riskiest first.
    pub fn select_step(&mut self, delta: i32) {
        let Some(review) = &self.review else {
            return;
        };
        let verdicts: Vec<FileVerdict> = self.verdicts.values().cloned().collect();
        let order = ai::review_order(review, &verdicts);
        if let Some(next) = step_in(&order, self.selected.as_deref(), delta) {
            self.selected = Some(next);
        }
    }

    // ---- AI review -------------------------------------------------------------------------

    /// Notes that a triage of `batches` calls started; returns the epoch its answers carry.
    pub fn begin_triage(&mut self, batches: usize) -> u64 {
        self.ai.triage = Some(Progress {
            done: 0,
            total: batches,
        });
        self.ai.triage_failed = None;
        self.ai.epoch
    }

    /// Takes the answer of triage batch `batch`; false when it is from before a cancel or a new
    /// analysis. The first answer with a summary sets it; a batch that failed leaves its files
    /// with the heuristic risk.
    pub fn finish_triage(
        &mut self,
        epoch: u64,
        reviewer: Reviewer,
        result: Result<Triage, String>,
    ) -> bool {
        if epoch != self.ai.epoch {
            return false;
        }
        let Some(progress) = self.ai.triage.as_mut() else {
            return false;
        };
        progress.done += 1;
        let (done, total) = (progress.done, progress.total);
        match result {
            Ok(triage) => {
                for v in triage.files {
                    if self.ai.deep.contains(&v.path) {
                        continue;
                    }
                    self.ai.reviewers.insert(v.path.clone(), reviewer.clone());
                    self.verdicts.insert(v.path.clone(), v);
                }
                if triage.summary.is_some() {
                    self.summary = triage.summary;
                }
            }
            Err(why) => {
                let failed = self.ai.triage_failed.as_ref().map_or(0, |f| f.0) + 1;
                self.ai.triage_failed = Some((failed, total, why));
            }
        }
        if done >= total {
            self.ai.triage = None;
            // The map shows what the review found: the risk, not the kind of change.
            if self.verdicts.values().any(|v| !v.findings.is_empty()) {
                self.color_mode = ColorMode::Risk;
            }
        }
        true
    }

    /// Notes that `path`'s file review started; false when it already runs.
    pub fn begin_file(&mut self, path: &str) -> bool {
        self.ai.errors.remove(path);
        self.ai.running.insert(path.to_string())
    }

    /// Takes the full review of `path`; false when it is from before a cancel or a new analysis.
    pub fn finish_file(
        &mut self,
        epoch: u64,
        path: &str,
        reviewer: Reviewer,
        result: Result<FileVerdict, String>,
    ) -> bool {
        if epoch != self.ai.epoch {
            return false;
        }
        self.ai.running.remove(path);
        match result {
            Ok(v) => {
                self.ai.errors.remove(path);
                self.ai.deep.insert(path.to_string());
                self.ai.reviewers.insert(path.to_string(), reviewer);
                self.verdicts.insert(path.to_string(), v);
            }
            Err(why) => {
                self.ai.errors.insert(path.to_string(), why);
            }
        }
        true
    }

    /// Stops every AI call: their answers, when they still arrive, are dropped. The host drops
    /// the tasks.
    pub fn cancel_ai(&mut self) {
        self.ai.stop();
    }

    /// Whether `path` has a full review.
    pub fn has_deep_review(&self, path: &str) -> bool {
        self.ai.deep.contains(path)
    }

    // ---- Diffs -----------------------------------------------------------------------------

    pub fn diff(&self, path: &str) -> Option<&DiffEntry> {
        self.diffs.iter().find(|(p, _)| p == path).map(|(_, d)| d)
    }

    /// Notes that `path`'s diff is wanted; true when the host has to load it.
    pub fn want_diff(&mut self, path: &str) -> bool {
        if self.diff(path).is_some() {
            return false;
        }
        if self.diffs.len() >= DIFF_CACHE {
            // The oldest that is not the one on screen.
            let drop = self
                .diffs
                .iter()
                .position(|(p, _)| Some(p.as_str()) != self.selected.as_deref())
                .unwrap_or(0);
            self.diffs.remove(drop);
        }
        self.diffs.push((path.to_string(), DiffEntry::Loading));
        true
    }

    /// Takes the diff the host loaded; false when it is from an older run or no longer wanted.
    pub fn finish_diff(&mut self, gen: u64, path: &str, result: Result<DiffData, String>) -> bool {
        if gen != self.gen {
            return false;
        }
        let Some((_, entry)) = self.diffs.iter_mut().find(|(p, _)| p == path) else {
            return false;
        };
        *entry = match result {
            Ok(data) => DiffEntry::Ready(data),
            Err(why) => DiffEntry::Failed(why),
        };
        true
    }

    // ---- Treemap ---------------------------------------------------------------------------

    /// The treemap of the review for a pane of `size`, laid out at the origin; its `size` exceeds the
    /// pane's when the tiles need the room.
    pub fn treemap(&mut self, size: Vec2) -> Arc<Layout> {
        let key = layout_key(self.gen, size);
        if let Some(c) = self.layout.as_ref().filter(|c| c.key == key) {
            return c.layout.clone();
        }
        let area = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(key.1 as f32, key.2 as f32));
        let layout = Arc::new(
            self.review
                .as_ref()
                .map_or_else(Layout::default, |r| treemap::layout_fitting(&r.files, area)),
        );
        self.layout = Some(LayoutCache {
            key,
            layout: layout.clone(),
        });
        layout
    }
}

/// What the treemap cache is keyed by: the run and the pane's size in whole pixels.
fn layout_key(gen: u64, size: Vec2) -> (u64, u32, u32) {
    (
        gen,
        size.x.max(0.0).round() as u32,
        size.y.max(0.0).round() as u32,
    )
}

/// The path `delta` places from `current` in `order`, stopping at either end; the first (or last)
/// when nothing is selected.
fn step_in(order: &[String], current: Option<&str>, delta: i32) -> Option<String> {
    let at = current.and_then(|c| order.iter().position(|p| p == c));
    let next = match (at, delta.signum()) {
        (_, 0) => return None,
        (None, d) if d > 0 => 0,
        (None, _) => order.len().checked_sub(1)?,
        (Some(i), d) if d > 0 => (i + 1).min(order.len() - 1),
        (Some(i), _) => i.saturating_sub(1),
    };
    order.get(next).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::changes_review::source::DiffSource;
    use crate::workspace::changes_review::{ChangeStatus, FileRole};
    use xade_core::{Effort, ProviderId};

    fn file(path: &str, lines: usize, risk: Risk) -> ReviewFile {
        ReviewFile {
            path: path.into(),
            from: None,
            status: ChangeStatus::Modified,
            added: lines,
            removed: 0,
            role: FileRole::Source,
            risk,
            reasons: Vec::new(),
        }
    }

    fn review(files: Vec<ReviewFile>) -> Review {
        Review {
            repo_root: "/r".into(),
            analyzed_dir: "/r".into(),
            source_label: String::new(),
            pr_state: None,
            pr_url: String::new(),
            pr_head: String::new(),
            pr_approved: None,
            context: String::new(),
            pr_body: String::new(),
            files,
            hidden: Vec::new(),
            diffs: DiffSource::default(),
        }
    }

    fn ready(files: Vec<ReviewFile>) -> ChangesReviewState {
        let mut s = ChangesReviewState::default();
        let gen = s.start(&CompareSpec::WorkingTree);
        s.finish(gen, Ok(review(files)));
        s
    }

    #[test]
    fn spec_follows_the_source_picker() {
        let mut s = ChangesReviewState::default();
        assert_eq!(s.spec(), Some(CompareSpec::WorkingTree));
        s.mode = SourceMode::Refs;
        assert_eq!(s.spec(), None);
        s.base_ref = " main ".into();
        s.head_ref = "feature".into();
        assert_eq!(
            s.spec(),
            Some(CompareSpec::Refs {
                base: "main".into(),
                head: "feature".into()
            })
        );
        s.mode = SourceMode::GitHubPr;
        assert_eq!(s.spec(), None);
        s.pr_input = "#12".into();
        assert_eq!(s.spec(), Some(CompareSpec::GitHubPr("#12".into())));
    }

    #[test]
    fn a_stale_result_is_dropped_and_a_reset_invalidates_the_running_one() {
        let mut s = ChangesReviewState::default();
        let first = s.start(&CompareSpec::WorkingTree);
        let second = s.start(&CompareSpec::WorkingTree);
        assert!(!s.finish(first, Err(ReviewError::NotARepo)));
        assert!(s.loading && s.error.is_none());
        s.reset();
        assert!(!s.finish(second, Err(ReviewError::NotARepo)));
        assert!(!s.loading && s.error.is_none());
        let third = s.start(&CompareSpec::WorkingTree);
        assert!(s.finish(third, Err(ReviewError::GitMissing)));
        assert_eq!(s.error, Some(ReviewError::GitMissing));
    }

    #[test]
    fn branches_fill_only_empty_refs() {
        let mut s = ChangesReviewState {
            head_ref: "mine".into(),
            ..ChangesReviewState::default()
        };
        s.set_branches(BranchList {
            branches: vec!["main".into(), "mine".into()],
            default_base: Some("main".into()),
            current: Some("other".into()),
        });
        assert_eq!((s.base_ref.as_str(), s.head_ref.as_str()), ("main", "mine"));
        assert_eq!(s.branches.len(), 2);
    }

    #[test]
    fn stepping_follows_the_order_and_stops_at_its_ends() {
        let order: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        assert_eq!(step_in(&order, None, 1).as_deref(), Some("a"));
        assert_eq!(step_in(&order, None, -1).as_deref(), Some("c"));
        assert_eq!(step_in(&order, Some("a"), 1).as_deref(), Some("b"));
        assert_eq!(step_in(&order, Some("c"), 1).as_deref(), Some("c"));
        assert_eq!(step_in(&order, Some("a"), -1).as_deref(), Some("a"));
        assert_eq!(step_in(&order, Some("gone"), 1).as_deref(), Some("a"));
        assert_eq!(step_in(&[], None, 1), None);
    }

    #[test]
    fn j_goes_to_the_riskiest_file_first() {
        let mut s = ready(vec![
            file("a.rs", 5, Risk::Low),
            file("b.rs", 5, Risk::High),
            file("c.rs", 50, Risk::Low),
        ]);
        s.select_step(1);
        assert_eq!(s.selected.as_deref(), Some("b.rs"));
        s.select_step(1);
        assert_eq!(s.selected.as_deref(), Some("c.rs"));
        s.select_step(-1);
        assert_eq!(s.selected.as_deref(), Some("b.rs"));
    }

    #[test]
    fn a_models_risk_moves_a_file_in_the_order() {
        let mut s = ready(vec![
            file("a.rs", 5, Risk::Low),
            file("b.rs", 5, Risk::Medium),
        ]);
        s.verdicts.insert(
            "a.rs".into(),
            FileVerdict {
                path: "a.rs".into(),
                risk: Risk::High,
                why: String::new(),
                tests: None,
                findings: Vec::new(),
            },
        );
        s.select_step(1);
        assert_eq!(s.selected.as_deref(), Some("a.rs"));
        let a = file("a.rs", 5, Risk::Low);
        assert_eq!(s.risk_of(&a), Risk::High);
    }

    #[test]
    fn reviewed_marks_follow_the_source() {
        let mut s = ready(vec![file("a.rs", 1, Risk::Low), file("b.rs", 1, Risk::Low)]);
        s.toggle_reviewed("a.rs");
        assert!(s.is_reviewed("a.rs") && !s.is_reviewed("b.rs"));
        // The same source again keeps the marks; another one starts over.
        s.start(&CompareSpec::WorkingTree);
        assert!(s.is_reviewed("a.rs"));
        s.start(&CompareSpec::GitHubPr("#3".into()));
        assert!(s.reviewed.is_empty());
        s.toggle_reviewed("a.rs");
        s.toggle_reviewed("a.rs");
        assert!(!s.is_reviewed("a.rs"));
    }

    #[test]
    fn the_diff_cache_is_bounded_and_keeps_the_selected_file() {
        let mut s = ready(vec![file("f0", 1, Risk::Low)]);
        s.selected = Some("f0".into());
        assert!(s.want_diff("f0"));
        assert!(!s.want_diff("f0"));
        for i in 1..=DIFF_CACHE + 3 {
            assert!(s.want_diff(&format!("f{i}")));
        }
        assert!(s.diffs.len() <= DIFF_CACHE);
        assert!(s.diff("f0").is_some(), "the selected file's diff stays");
        assert!(s.diff("f1").is_none());
    }

    #[test]
    fn a_diff_answer_lands_only_on_its_own_run_and_request() {
        let mut s = ready(vec![file("a.rs", 1, Risk::Low)]);
        let gen = s.gen;
        assert!(s.want_diff("a.rs"));
        assert!(!s.finish_diff(gen + 1, "a.rs", Err("late".into())));
        assert!(!s.finish_diff(gen, "other.rs", Err("never asked".into())));
        assert!(matches!(s.diff("a.rs"), Some(DiffEntry::Loading)));
        assert!(s.finish_diff(gen, "a.rs", Err("boom".into())));
        assert!(matches!(s.diff("a.rs"), Some(DiffEntry::Failed(w)) if w == "boom"));
        // A new analysis drops every diff.
        s.start(&CompareSpec::WorkingTree);
        assert!(s.diff("a.rs").is_none());
    }

    #[test]
    fn the_treemap_is_laid_out_again_only_for_a_new_run_or_size() {
        let mut s = ready(vec![file("a.rs", 5, Risk::Low), file("b.rs", 9, Risk::Low)]);
        let size = Vec2::new(400.2, 300.0);
        let first = s.treemap(size);
        assert_eq!(first.tiles.len(), 2);
        assert!(Arc::ptr_eq(&first, &s.treemap(Vec2::new(399.8, 300.0))));
        assert!(!Arc::ptr_eq(&first, &s.treemap(Vec2::new(500.0, 300.0))));
        assert_eq!(layout_key(3, Vec2::new(10.4, 20.6)), (3, 10, 21));
    }

    fn verdict(path: &str, risk: Risk, findings: usize) -> FileVerdict {
        FileVerdict {
            path: path.into(),
            risk,
            why: "why".into(),
            tests: None,
            findings: (0..findings)
                .map(|_| ai::Finding {
                    line: None,
                    severity: ai::Severity::Minor,
                    text: "x".into(),
                })
                .collect(),
        }
    }

    fn me() -> Reviewer {
        (ProviderId::Claude, "m".into())
    }

    fn triage(files: Vec<FileVerdict>, summary: bool) -> Triage {
        Triage {
            files,
            summary: summary.then(|| Summary {
                text: "all".into(),
                overall: Risk::High,
                order: Vec::new(),
            }),
            skipped: 0,
        }
    }

    fn pr_ready(state: PrState) -> ChangesReviewState {
        let mut s = ready(vec![file("a.rs", 5, Risk::Low)]);
        if let Some(r) = s.review.as_mut() {
            r.pr_state = Some(state);
            r.pr_url = "https://github.com/o/r/pull/7".into();
        }
        s
    }

    fn commentable() -> ChangesReviewState {
        let mut s = pr_ready(PrState::Open);
        if let Some(r) = s.review.as_mut() {
            r.pr_head = "a".repeat(40);
        }
        s
    }

    #[test]
    fn a_comment_is_edited_first_sent_once_and_marks_its_finding() {
        let url = "https://github.com/o/r/pull/7";
        let mut s = commentable();
        s.open_comment("a.rs", 3, "Null check missing.");
        assert_eq!(s.comment.as_ref().unwrap().text, "Null check missing.");
        // The user edits the text; what is sent is the edited one, trimmed.
        s.comment.as_mut().unwrap().text = "  Please add a null check.\n".into();
        let sent = s.send_comment().unwrap();
        assert_eq!(
            sent,
            LineComment {
                url: url.into(),
                head: "a".repeat(40),
                path: "a.rs".into(),
                line: 3,
                body: "Please add a null check.".into(),
            }
        );
        assert_eq!(s.send_comment(), None, "one click sends once");
        s.close_comment();
        assert!(
            s.comment.is_some(),
            "a comment on its way cannot be dropped"
        );
        // An answer for another line or PR is not this one's.
        assert!(!s.finish_comment(url, "a.rs", 4, Ok(())));
        assert!(!s.finish_comment("https://github.com/o/r/pull/8", "a.rs", 3, Ok(())));
        assert!(s.finish_comment(url, "a.rs", 3, Ok(())));
        assert!(s.comment.is_none());
        assert!(s.is_posted("a.rs", 3, "Null check missing."));
        assert!(!s.is_posted("a.rs", 4, "Null check missing."));
    }

    #[test]
    fn a_failed_comment_keeps_its_text_for_another_try_and_cancel_drops_it() {
        let url = "https://github.com/o/r/pull/7";
        let mut s = commentable();
        s.open_comment("a.rs", 3, "x");
        s.comment.as_mut().unwrap().text = "my words".into();
        s.send_comment().unwrap();
        assert!(s.finish_comment(url, "a.rs", 3, Err("line must be part of the diff".into())));
        let c = s.comment.clone().unwrap();
        assert_eq!(c.text, "my words");
        assert_eq!(
            c.phase,
            CommentPhase::Failed("line must be part of the diff".into())
        );
        assert!(!s.is_posted("a.rs", 3, "x"));
        assert!(s.send_comment().is_some(), "retry");
        s.finish_comment(url, "a.rs", 3, Err("again".into()));
        s.close_comment();
        assert!(s.comment.is_none());
        // Nothing to send for an empty text.
        s.open_comment("a.rs", 3, "x");
        s.comment.as_mut().unwrap().text = " \n".into();
        assert_eq!(s.send_comment(), None);
    }

    #[test]
    fn only_a_pr_with_a_head_can_be_commented_on_and_a_new_run_drops_the_draft() {
        let mut s = ready(vec![file("a.rs", 5, Risk::Low)]);
        s.open_comment("a.rs", 3, "x");
        assert!(s.comment.is_none(), "not a PR");
        assert!(!pr_ready(PrState::Open).can_comment(), "no head commit");
        for state in [PrState::Open, PrState::Merged, PrState::Closed] {
            let mut s = commentable();
            s.review.as_mut().unwrap().pr_state = Some(state);
            assert!(s.can_comment(), "{state:?}");
        }
        let mut s = commentable();
        s.open_comment("a.rs", 3, "x");
        s.start(&CompareSpec::WorkingTree);
        assert!(s.comment.is_none(), "the draft belonged to the old review");
    }

    #[test]
    fn only_an_open_pr_can_be_approved_and_only_after_a_second_click() {
        let url = "https://github.com/o/r/pull/7";
        for state in [PrState::Merged, PrState::Closed] {
            assert_eq!(pr_ready(state).approvable(), None, "{state:?}");
        }
        assert_eq!(
            ready(vec![file("a.rs", 5, Risk::Low)]).approvable(),
            None,
            "not a PR"
        );
        for state in [PrState::Open, PrState::Draft] {
            let mut s = pr_ready(state);
            assert_eq!(s.approvable(), Some(url));
            // Without the first click (the confirm step) nothing is sent.
            assert_eq!(s.confirm_approval(), None);
            assert_eq!(s.approval, Approval::Idle);
            s.approval = Approval::Confirm;
            assert_eq!(s.confirm_approval().as_deref(), Some(url));
            assert_eq!(s.approval, Approval::Running);
            // A second confirm while it runs sends nothing again.
            assert_eq!(s.confirm_approval(), None);
        }
    }

    #[test]
    fn an_approval_already_on_the_pr_is_shown_when_the_analysis_lands() {
        let url = "https://github.com/o/r/pull/7";
        let review = |approved: Option<bool>| {
            let mut s = pr_ready(PrState::Open);
            let mut r = s.review.take().unwrap();
            r.pr_approved = approved;
            r
        };
        let mut s = pr_ready(PrState::Open);
        let gen = s.start(&CompareSpec::GitHubPr("#7".into()));
        assert!(s.finish(gen, Ok(review(Some(true)))));
        assert_eq!(s.approval, Approval::Done, "already approved by me");
        assert_eq!(s.approvable(), Some(url), "the button is just not offered");
        // Unknown leaves it; a withdrawn approval is not kept; a send in flight is not touched.
        let gen = s.start(&CompareSpec::GitHubPr("#7".into()));
        assert!(s.finish(gen, Ok(review(None))));
        assert_eq!(s.approval, Approval::Done);
        let gen = s.start(&CompareSpec::GitHubPr("#7".into()));
        assert!(s.finish(gen, Ok(review(Some(false)))));
        assert_eq!(s.approval, Approval::Idle);
        s.approval = Approval::Running;
        let gen = s.start(&CompareSpec::GitHubPr("#7".into()));
        assert!(s.finish(gen, Ok(review(Some(true)))));
        assert_eq!(s.approval, Approval::Running);
    }

    #[test]
    fn an_approval_error_says_what_gh_said_and_never_calls_itself_an_analysis() {
        use crate::windows::changes_review::{approval_error_text, error_text};
        let said = "failed to create review: Can not approve your own pull request";
        assert_eq!(approval_error_text(&ReviewError::Failed(said.into())), said);
        assert_eq!(
            approval_error_text(&ReviewError::GhMissing),
            error_text(&ReviewError::GhMissing)
        );
        assert_eq!(
            approval_error_text(&ReviewError::GhUnauthenticated),
            error_text(&ReviewError::GhUnauthenticated)
        );
        assert!(!approval_error_text(&ReviewError::Failed("x".into())).contains("Analysis"));
    }

    #[test]
    fn an_approval_answer_lands_only_on_the_pr_that_asked_and_a_new_run_starts_over() {
        let url = "https://github.com/o/r/pull/7";
        let mut s = pr_ready(PrState::Open);
        s.approval = Approval::Running;
        assert!(!s.finish_approval("https://github.com/o/r/pull/8", Ok(())));
        assert_eq!(s.approval, Approval::Running);
        assert!(s.finish_approval(url, Err("no".into())));
        assert_eq!(s.approval, Approval::Failed("no".into()));
        assert!(!s.finish_approval(url, Ok(())), "nothing is running");
        s.approval = Approval::Running;
        assert!(s.finish_approval(url, Ok(())));
        assert_eq!(s.approval, Approval::Done);
        s.start(&CompareSpec::GitHubPr("#8".into()));
        assert_eq!(s.approval, Approval::Idle);
        // The same source again keeps it.
        s.approval = Approval::Done;
        s.start(&CompareSpec::GitHubPr("#8".into()));
        assert_eq!(s.approval, Approval::Done);
    }

    #[test]
    fn a_finished_triage_that_found_something_colors_the_map_by_risk() {
        let files = || vec![file("a.rs", 5, Risk::Low), file("b.rs", 5, Risk::Low)];
        let mut s = ready(files());
        assert_eq!(s.color_mode, ColorMode::Change);
        let epoch = s.begin_triage(2);
        assert!(s.finish_triage(
            epoch,
            me(),
            Ok(triage(vec![verdict("a.rs", Risk::High, 1)], true))
        ));
        assert_eq!(s.color_mode, ColorMode::Change, "still running");
        assert!(s.finish_triage(epoch, me(), Err("no luck".into())));
        assert_eq!(s.color_mode, ColorMode::Risk);
        // The user may switch back; nothing flips it again until the next triage ends.
        s.color_mode = ColorMode::Change;
        assert!(!s.finish_triage(epoch, me(), Ok(Triage::default())));
        assert_eq!(s.color_mode, ColorMode::Change);

        // A review that found nothing leaves the choice alone.
        let mut s = ready(files());
        let epoch = s.begin_triage(1);
        assert!(s.finish_triage(
            epoch,
            me(),
            Ok(triage(vec![verdict("a.rs", Risk::Low, 0)], true))
        ));
        assert_eq!(s.color_mode, ColorMode::Change);
    }

    #[test]
    fn triage_batches_merge_as_they_arrive_and_a_failed_one_leaves_the_rest() {
        let mut s = ready(vec![
            file("a.rs", 5, Risk::Low),
            file("b.rs", 5, Risk::Low),
            file("c.rs", 5, Risk::Low),
        ]);
        let epoch = s.begin_triage(3);
        assert!(s.finish_triage(
            epoch,
            me(),
            Ok(triage(vec![verdict("a.rs", Risk::High, 0)], true))
        ));
        assert_eq!(s.risk_of(&file("a.rs", 5, Risk::Low)), Risk::High);
        assert!(s.summary.is_some());
        assert_eq!(s.ai.triage, Some(Progress { done: 1, total: 3 }));
        assert!(s.finish_triage(epoch, me(), Err("no luck".into())));
        assert!(s.finish_triage(
            epoch,
            me(),
            Ok(triage(vec![verdict("c.rs", Risk::Medium, 0)], false))
        ));
        assert_eq!(s.ai.triage, None, "all batches answered");
        assert_eq!(s.ai.triage_failed, Some((1, 3, "no luck".into())));
        assert!(s.verdicts.contains_key("a.rs") && s.verdicts.contains_key("c.rs"));
        assert!(
            !s.verdicts.contains_key("b.rs"),
            "b keeps its heuristic risk"
        );
        assert!(s.summary.is_some(), "a later batch never drops the summary");
    }

    #[test]
    fn an_answer_after_a_cancel_or_a_new_analysis_is_dropped() {
        let mut s = ready(vec![file("a.rs", 5, Risk::Low)]);
        let epoch = s.begin_triage(2);
        s.cancel_ai();
        assert!(s.ai.triage.is_none() && !s.ai.batch_running());
        assert!(!s.finish_triage(
            epoch,
            me(),
            Ok(triage(vec![verdict("a.rs", Risk::High, 0)], true))
        ));
        assert!(s.verdicts.is_empty() && s.summary.is_none());

        s.begin_file("a.rs");
        let epoch = s.ai.epoch;
        s.start(&CompareSpec::WorkingTree);
        assert!(!s.finish_file(epoch, "a.rs", me(), Ok(verdict("a.rs", Risk::High, 1))));
        assert!(s.ai.running.is_empty() && s.verdicts.is_empty());
        // A reset moves the epoch on too, and keeps the model chosen for the window.
        s.ai.choice = Some(AiChoice {
            provider: ProviderId::Claude,
            model_id: "m".into(),
            effort: Effort::Default,
        });
        let before = s.ai.epoch;
        s.reset();
        assert!(s.ai.epoch > before && s.ai.choice.is_some());
    }

    #[test]
    fn a_triage_never_replaces_a_full_review() {
        let mut s = ready(vec![file("a.rs", 9, Risk::Low), file("b.rs", 5, Risk::Low)]);
        assert!(s.begin_file("a.rs") && s.begin_file("b.rs"));
        let epoch = s.ai.epoch;
        assert!(s.finish_file(epoch, "a.rs", me(), Ok(verdict("a.rs", Risk::High, 2))));
        assert!(s.finish_file(epoch, "b.rs", me(), Err("boom".into())));
        assert_eq!(s.ai.errors.get("b.rs").map(String::as_str), Some("boom"));
        assert!(s.has_deep_review("a.rs") && !s.has_deep_review("b.rs"));

        let t = s.begin_triage(1);
        s.finish_triage(
            t,
            me(),
            Ok(triage(
                vec![
                    verdict("a.rs", Risk::Low, 0),
                    verdict("b.rs", Risk::Medium, 0),
                ],
                false,
            )),
        );
        assert_eq!(s.verdicts["a.rs"].findings.len(), 2, "a keeps its findings");
        assert_eq!(s.verdicts["b.rs"].risk, Risk::Medium);
        // Asking again clears the error.
        assert!(s.begin_file("b.rs"));
        assert!(s.ai.errors.is_empty());
        assert!(!s.begin_file("b.rs"), "it already runs");
    }

    #[test]
    fn a_new_analysis_drops_every_answer_of_the_model() {
        let mut s = ready(vec![file("a.rs", 5, Risk::Low)]);
        s.verdicts
            .insert("a.rs".into(), verdict("a.rs", Risk::High, 1));
        s.ai.deep.insert("a.rs".into());
        s.ai.reviewers.insert("a.rs".into(), me());
        s.summary = Some(Summary {
            text: "s".into(),
            overall: Risk::Low,
            order: Vec::new(),
        });
        let epoch = s.ai.epoch;

        // Even the very same line counts can hide another edit: nothing survives.
        let gen = s.start(&CompareSpec::WorkingTree);
        s.finish(gen, Ok(review(vec![file("a.rs", 5, Risk::Low)])));
        assert!(s.verdicts.is_empty() && s.summary.is_none());
        assert!(!s.has_deep_review("a.rs") && s.ai.reviewers.is_empty());
        assert_ne!(s.ai.epoch, epoch, "calls in flight are stopped");

        // An error keeps nothing either.
        s.verdicts
            .insert("a.rs".into(), verdict("a.rs", Risk::High, 0));
        let gen = s.start(&CompareSpec::WorkingTree);
        s.finish(gen, Err(ReviewError::NotARepo));
        assert!(s.verdicts.is_empty());
    }

    #[test]
    fn a_reset_keeps_the_view_settings_and_drops_the_rest() {
        let mut s = ready(vec![file("a.rs", 1, Risk::Low)]);
        s.color_mode = ColorMode::Risk;
        s.split_x = Some(500.0);
        s.banner_h = Some(120.0);
        s.selected = Some("a.rs".into());
        s.reset();
        assert_eq!((s.color_mode, s.split_x), (ColorMode::Risk, Some(500.0)));
        assert_eq!(s.banner_h, Some(120.0));
        assert!(s.review.is_none() && s.selected.is_none());
    }

    // A verdict is dropped by a new analysis even when the line counts match.
    #[tokio::test]
    async fn a_verdict_does_not_survive_a_same_size_edit() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let git = |args: &[&str]| {
            let o = std::process::Command::new("git")
                .arg("-C")
                .arg(d)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(o.status.success());
        };
        git(&["init", "-q"]);
        std::fs::write(d.join("pay.rs"), "fn pay() { charge(10); }\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "i"]);
        std::fs::write(d.join("pay.rs"), "fn pay() { charge(20); }\n").unwrap();
        let mut s = ChangesReviewState::default();
        let g = s.start(&CompareSpec::WorkingTree);
        let r = crate::workspace::changes_review::source::review(d, CompareSpec::WorkingTree)
            .await
            .unwrap();
        s.finish(g, Ok(r));
        s.verdicts.insert(
            "pay.rs".into(),
            FileVerdict {
                path: "pay.rs".into(),
                risk: Risk::Low,
                why: "safe".into(),
                tests: None,
                findings: Vec::new(),
            },
        );
        // The user rewrites the change to something dangerous, same +1/-1.
        std::fs::write(d.join("pay.rs"), "fn pay() { charge(-9999); }\n").unwrap();
        let g = s.start(&CompareSpec::WorkingTree);
        let r = crate::workspace::changes_review::source::review(d, CompareSpec::WorkingTree)
            .await
            .unwrap();
        s.finish(g, Ok(r));
        assert!(
            !s.verdicts.contains_key("pay.rs"),
            "the old verdict still describes the new content"
        );
    }

    // A triage begun while a run loads is dropped when the new review lands.
    #[test]
    fn a_triage_begun_during_loading_is_dropped_by_the_new_review() {
        let mut s = ready(vec![file("a.rs", 5, Risk::Low)]);
        let gen = s.start(&CompareSpec::WorkingTree);
        // `ai_ui::controls` does not check `loading`; the host snapshots the OLD review.
        let epoch = s.begin_triage(1);
        s.finish(gen, Ok(review(vec![file("b.rs", 5, Risk::Low)])));
        let summary = Summary {
            text: "about the old review".into(),
            overall: Risk::High,
            order: vec![],
        };
        let triage = Triage {
            files: vec![],
            summary: Some(summary),
            skipped: 0,
        };
        let taken = s.finish_triage(epoch, (ProviderId::Claude, "m".into()), Ok(triage));
        assert!(
            !taken,
            "an answer about the previous review was applied to the new one"
        );
    }

    // a restored window analyzes once a scan moves it onto a repo.
    #[test]
    fn a_restored_window_in_a_multi_repo_workspace_runs_git_after_the_scan() {
        use crate::app::GitScan;
        use crate::windows::changes_review_window::{
            show, ChangesReviewView, ChangesReviewWindowVm, PrAction,
        };
        use crate::workspace::git::discover::{Discovery, RepoInfo, RepoKind};
        use std::collections::HashMap;
        let root = std::path::PathBuf::from("/w");
        let id = xade_core::WorkspaceId(uuid::Uuid::new_v4());
        let ws = vec![xade_core::Workspace {
            id,
            root_path: root.clone(),
            display_name: "w".into(),
            last_opened_at: time::OffsetDateTime::now_utc(),
            is_open: true,
        }];
        let mut vm = ChangesReviewWindowVm::restored();
        let git = HashMap::new();
        let ctx = egui::Context::default();
        let mut actions = Vec::new();
        let mut md = egui_commonmark::CommonMarkCache::default();
        let mut frame = |scans: &HashMap<xade_core::WorkspaceId, GitScan>,
                         vm: &mut ChangesReviewWindowVm| {
            let view = ChangesReviewView {
                workspaces: &ws,
                scope: Some(id),
                scans,
                git: &git,
                focused: true,
                ai_providers: &[],
                chat_target: None,
            };
            ctx.run_ui(egui::RawInput::default(), |ui| {
                let a = show(ui, vm, &view, &mut md).changes_review;
                // What the host does with it (`run_changes_review_action`).
                if let Some(PrAction::UseRepo(r)) = &a {
                    vm.show_repo(r.clone());
                }
                actions.push(a);
            })
            .drop_without_applying_deltas();
        };
        let mut scans = HashMap::new();
        frame(&scans, &mut vm); // scan requested
        let repo = |n: &str| RepoInfo {
            path: root.join(n),
            kind: RepoKind::Nested,
            is_symlink: false,
        };
        scans.insert(
            id,
            GitScan {
                gen: 1,
                discovery: Some(Discovery {
                    repos: vec![repo("a"), repo("b")],
                    ..Discovery::default()
                }),
                scanning: false,
            },
        );
        for _ in 0..4 {
            frame(&scans, &mut vm);
        }
        assert!(
            !actions
                .iter()
                .flatten()
                .any(|a| matches!(a, PrAction::Analyze { .. })),
            "restoring ran an analysis: {actions:?}"
        );
    }

    // The sidebar's workspace only names where a window starts; after that the user picks the repo.
    #[test]
    fn a_window_keeps_its_repo_when_the_sidebar_workspace_changes() {
        use crate::app::GitScan;
        use crate::windows::changes_review_window::{
            show, ChangesReviewView, ChangesReviewWindowVm, PrAction,
        };
        use crate::workspace::git::discover::{Discovery, RepoInfo, RepoKind};
        use std::collections::HashMap;
        let workspace = |root: &str| xade_core::Workspace {
            id: xade_core::WorkspaceId(uuid::Uuid::new_v4()),
            root_path: root.into(),
            display_name: root.trim_start_matches('/').into(),
            last_opened_at: time::OffsetDateTime::now_utc(),
            is_open: true,
        };
        let (one, two) = (workspace("/w1"), workspace("/w2"));
        let scan = |repo: &str| GitScan {
            gen: 1,
            discovery: Some(Discovery {
                repos: vec![RepoInfo {
                    path: repo.into(),
                    kind: RepoKind::Nested,
                    is_symlink: false,
                }],
                ..Discovery::default()
            }),
            scanning: false,
        };
        let scans: HashMap<_, _> = [(one.id, scan("/w1/a")), (two.id, scan("/w2/b"))].into();
        let ws = vec![one.clone(), two.clone()];
        let git = HashMap::new();
        let ctx = egui::Context::default();
        let mut md = egui_commonmark::CommonMarkCache::default();
        let mut run = |vm: &mut ChangesReviewWindowVm, scope| {
            let view = ChangesReviewView {
                workspaces: &ws,
                scope: Some(scope),
                scans: &scans,
                git: &git,
                focused: true,
                ai_providers: &[],
                chat_target: None,
            };
            let mut actions = Vec::new();
            for _ in 0..3 {
                ctx.run_ui(egui::RawInput::default(), |ui| {
                    actions.push(show(ui, vm, &view, &mut md).changes_review);
                })
                .drop_without_applying_deltas();
            }
            actions
        };
        // A new window starts on the sidebar workspace's repo...
        let mut vm = ChangesReviewWindowVm::restored();
        run(&mut vm, one.id);
        assert_eq!(vm.repo, Some("/w1/a".into()));
        // ...and stays there when the sidebar moves to another workspace.
        let actions = run(&mut vm, two.id);
        assert_eq!(
            vm.repo,
            Some("/w1/a".into()),
            "the window followed the sidebar"
        );
        assert!(
            !actions
                .iter()
                .flatten()
                .any(|a| matches!(a, PrAction::UseRepo(_) | PrAction::Analyze { .. })),
            "{actions:?}"
        );
        // Another window opened now starts on the sidebar's workspace instead.
        let mut other = ChangesReviewWindowVm::restored();
        run(&mut other, two.id);
        assert_eq!(other.repo, Some("/w2/b".into()));
    }
}
