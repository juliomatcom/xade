//! The Changes Review's AI calls: the triage in batches, and one file's review. Each
//! call is one read-only throwaway turn (`ManagerCmd::AskReadOnly`) over the analyzed folder;
//! dropping a task drops its pending answers, which stops the turns.

use std::future::Future;
use std::sync::Arc;

use tokio::sync::{oneshot, watch};
use tokio::task::JoinSet;
use xade_runtime::ManagerCmd;

use super::*;
use crate::windows::changes_review::{AiChoice, AiJob, Reviewer};
use crate::workspace::changes_review::ai::{self, FileVerdict, Triage};

/// File reviews in flight at once.
pub const FILES_PARALLEL: usize = 3;
/// What the triage prompt carries of the diffs: as much as a conversation's review (100 kB), shared
/// among the files, none under `EXCERPT_MIN` (the model reads the file for the rest).
const EXCERPT_TOTAL: usize = 100_000;
const EXCERPT_MIN: usize = 1_500;
const EXCERPT_MAX: usize = 30_000;
/// What a file review's prompt carries of the file's diff.
const FILE_DIFF: usize = 200_000;

/// Runs jobs `0..count`, at most `parallel` at once; with `first_alone`, job 0 runs by itself
/// before the rest start. Dropping the future drops every job in flight.
pub async fn run_pool<F, Fut>(count: usize, first_alone: bool, parallel: usize, job: F)
where
    F: Fn(usize) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    let mut running = JoinSet::new();
    let mut next = 0;
    if first_alone && count > 0 {
        job(0).await;
        next = 1;
    }
    while next < count {
        while running.len() >= parallel.max(1) {
            running.join_next().await;
        }
        running.spawn(job(next));
        next += 1;
    }
    while running.join_next().await.is_some() {}
}

/// Asks, and reads the answer; an answer that does not parse is asked for once more (a model
/// slips now and then), and the second failure is the result.
pub async fn ask_retrying<T, A, Fut>(
    ask: A,
    parse: impl Fn(&str) -> Result<T, String>,
) -> Result<T, String>
where
    A: Fn() -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    match parse(&ask().await?) {
        Ok(v) => Ok(v),
        Err(_) => parse(&ask().await?),
    }
}

/// One read-only turn of `choice` over `cwd`; the answer's text.
async fn ask_model(
    cmd_tx: &tokio::sync::mpsc::UnboundedSender<ManagerCmd>,
    choice: &AiChoice,
    cwd: &std::path::Path,
    prompt: String,
) -> Result<String, String> {
    let t = &crate::i18n::t().windows;
    let (reply, answer) = oneshot::channel();
    // Dropping `answer` (the task is aborted) is what stops the turn.
    let (_keep_open, cancel) = watch::channel(false);
    cmd_tx
        .send(ManagerCmd::AskReadOnly {
            provider: choice.provider,
            model_id: Some(choice.model_id.clone()),
            effort: Some(choice.effort),
            cwd: cwd.to_path_buf(),
            prompt,
            cancel,
            reply,
        })
        .map_err(|_| t.pr_ai_shutdown.to_string())?;
    answer
        .await
        .unwrap_or_else(|_| Err(t.pr_ai_stopped.to_string()))
        .map(|out| out.text)
}

/// What a call needs of the app, copied out so the task owns it.
#[derive(Clone)]
struct Call {
    id: ChangesReviewId,
    review: Arc<Review>,
    choice: AiChoice,
    epoch: u64,
    bridge: crate::app::msg::Bridge,
    cmd_tx: tokio::sync::mpsc::UnboundedSender<ManagerCmd>,
}

impl Call {
    fn reviewer(&self) -> Reviewer {
        (self.choice.provider, self.choice.model_id.clone())
    }

    async fn ask(&self, prompt: String) -> Result<String, String> {
        ask_model(
            &self.cmd_tx,
            &self.choice,
            &self.review.analyzed_dir,
            prompt,
        )
        .await
    }

    /// The triage of `batch` (the whole change, in one call), answered to the app.
    async fn triage(&self, batch: &[usize]) {
        let paths: Vec<String> = batch
            .iter()
            .filter_map(|&ix| self.review.files.get(ix))
            .map(|f| f.path.clone())
            .collect();
        let per_file = (EXCERPT_TOTAL / paths.len().max(1)).clamp(EXCERPT_MIN, EXCERPT_MAX);
        let excerpts = self
            .review
            .diffs
            .unified(&paths, per_file, EXCERPT_TOTAL)
            .await;
        let prompt = ai::triage_prompt(&self.review, batch, &excerpts);
        let result: Result<Triage, String> = ask_retrying(
            || self.ask(prompt.clone()),
            |text| ai::parse_triage_with(text, &self.review, &excerpts),
        )
        .await;
        self.bridge.send(UiMsg::PrAiTriage {
            id: self.id,
            epoch: self.epoch,
            reviewer: self.reviewer(),
            result,
        });
    }

    /// The full review of `path`, answered to the app.
    async fn file(&self, path: String) {
        let result = self.file_verdict(&path).await;
        self.bridge.send(UiMsg::PrAiFile {
            id: self.id,
            epoch: self.epoch,
            reviewer: self.reviewer(),
            path,
            result,
        });
    }

    async fn file_verdict(&self, path: &str) -> Result<FileVerdict, String> {
        let file = self
            .review
            .file(path)
            .ok_or_else(|| crate::i18n::t().windows.pr_ai_stopped.to_string())?;
        let unified = self
            .review
            .diffs
            .unified(&[path.to_string()], FILE_DIFF, FILE_DIFF)
            .await
            .into_iter()
            .next()
            .map(|(_, text)| text)
            .unwrap_or_default();
        let prompt = ai::file_prompt(&self.review, file, &unified);
        let answer = self.ask(prompt).await?;
        ai::parse_file(&answer, &self.review, path, &unified)
    }
}

impl PrTasks {
    pub(super) fn abort_ai(&mut self) {
        if let Some(old) = self.triage.take() {
            old.abort();
        }
        for old in self.files.drain(..) {
            old.abort();
        }
    }
}

impl App {
    /// The call's inputs, or `None` when there is nothing to review.
    fn pr_call(&self, id: ChangesReviewId) -> Option<Call> {
        let w = self.changes_review_windows.get(&id)?;
        let review = w.review.review.clone().filter(|r| !r.files.is_empty())?;
        Some(Call {
            id,
            review: Arc::new(review),
            choice: w.review.ai.choice.clone()?,
            epoch: w.review.ai.epoch,
            bridge: self.bridge.clone(),
            cmd_tx: self.cmd_tx.clone(),
        })
    }

    /// Runs `job` on `choice` (the model the dialog picked, or the window's last one).
    pub fn run_pr_ai(&mut self, id: ChangesReviewId, job: AiJob, choice: AiChoice) {
        if let Some(w) = self.changes_review_windows.get_mut(&id) {
            w.review.ai.choice = Some(choice);
        }
        match job {
            AiJob::Triage => self.start_pr_triage(id),
            AiJob::File(path) => self.start_pr_files(id, vec![path]),
        }
    }

    /// The triage: one call with the whole change, like the review of a conversation's changes.
    fn start_pr_triage(&mut self, id: ChangesReviewId) {
        let Some(call) = self.pr_call(id) else {
            return;
        };
        let batches = ai::triage_batches(&call.review);
        let Some(batch) = batches.into_iter().next() else {
            return;
        };
        let Some(w) = self.changes_review_windows.get_mut(&id) else {
            return;
        };
        w.review.begin_triage(1);
        let tasks = self.pr_tasks.entry(id).or_default();
        if let Some(old) = tasks.triage.take() {
            old.abort();
        }
        tasks.triage = Some(self.rt.spawn(async move {
            call.triage(&batch).await;
        }));
    }

    /// Full reviews of `paths`, a few at a time.
    fn start_pr_files(&mut self, id: ChangesReviewId, paths: Vec<String>) {
        let Some(call) = self.pr_call(id) else {
            return;
        };
        let Some(w) = self.changes_review_windows.get_mut(&id) else {
            return;
        };
        let paths: Vec<String> = paths
            .into_iter()
            .filter(|p| w.review.begin_file(p))
            .collect();
        if paths.is_empty() {
            return;
        }
        let paths = Arc::new(paths);
        let tasks = self.pr_tasks.entry(id).or_default();
        tasks.files.retain(|h| !h.is_finished());
        tasks.files.push(self.rt.spawn(async move {
            run_pool(paths.len(), false, FILES_PARALLEL, |i| {
                let (call, path) = (call.clone(), paths[i].clone());
                async move { call.file(path).await }
            })
            .await;
        }));
    }

    /// Stops every AI call of window `id`.
    pub fn cancel_pr_ai(&mut self, id: ChangesReviewId) {
        if let Some(w) = self.changes_review_windows.get_mut(&id) {
            w.review.cancel_ai();
        }
        if let Some(tasks) = self.pr_tasks.get_mut(&id) {
            tasks.abort_ai();
        }
    }

    pub(in crate::app) fn on_pr_ai_triage(
        &mut self,
        id: ChangesReviewId,
        epoch: u64,
        reviewer: Reviewer,
        result: Result<Triage, String>,
    ) {
        if let Some(w) = self.changes_review_windows.get_mut(&id) {
            w.review.finish_triage(epoch, reviewer, result);
        }
    }

    pub(in crate::app) fn on_pr_ai_file(
        &mut self,
        id: ChangesReviewId,
        epoch: u64,
        reviewer: Reviewer,
        path: String,
        result: Result<FileVerdict, String>,
    ) {
        if let Some(w) = self.changes_review_windows.get_mut(&id) {
            w.review.finish_file(epoch, &path, reviewer, result);
        }
    }

    /// Puts `prompt` in the message box of the chat an `Ask in chat` goes to, after what is there,
    /// and brings that chat forward. Never sends.
    pub(in crate::app) fn pr_ask_in_chat(&mut self, prompt: &str) {
        let Some(session) = self.review_target() else {
            return;
        };
        if let Some((&mid, multi)) = self
            .multi_sessions
            .iter_mut()
            .find(|(_, m)| m.member_ids.contains(&session))
        {
            append_prompt(&mut multi.input, prompt);
            multi.focus_input = true;
            self.focus(WindowKind::MultiSession(mid));
            return;
        }
        let Some(vm) = self.sessions.get_mut(&session) else {
            return;
        };
        append_prompt(&mut vm.input, prompt);
        vm.focus_input = true;
        self.focus(WindowKind::Session(session));
    }

    /// The chat an `Ask in chat` goes to, by title; `None` when there is none.
    pub fn pr_chat_label(&self) -> Option<String> {
        let id = self.review_target()?;
        let title = &self.sessions.get(&id)?.session.title;
        Some(if title.is_empty() {
            crate::i18n::t().windows.session_untitled.to_string()
        } else {
            title.clone()
        })
    }
}

fn append_prompt(buf: &mut String, prompt: &str) {
    if buf.trim().is_empty() {
        buf.clear();
    } else {
        if !buf.ends_with('\n') {
            buf.push('\n');
        }
        buf.push('\n');
    }
    buf.push_str(prompt);
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn the_first_job_runs_alone_and_the_rest_at_most_two_at_a_time() {
        let started = Arc::new(Mutex::new(Vec::new()));
        let (now, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let first_done_before_others = Arc::new(AtomicUsize::new(0));
        run_pool(6, true, 2, |i| {
            let (started, now, peak, first) = (
                started.clone(),
                now.clone(),
                peak.clone(),
                first_done_before_others.clone(),
            );
            async move {
                started.lock().unwrap().push(i);
                let n = now.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(n, Ordering::SeqCst);
                if i == 0 {
                    // Nothing else is in flight while job 0 runs.
                    first.store(n, Ordering::SeqCst);
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
                now.fetch_sub(1, Ordering::SeqCst);
            }
        })
        .await;
        assert_eq!(started.lock().unwrap()[0], 0, "the first batch goes first");
        assert_eq!(first_done_before_others.load(Ordering::SeqCst), 1);
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        assert_eq!(started.lock().unwrap().len(), 6);
    }

    #[tokio::test]
    async fn without_a_leader_every_job_may_start_together_up_to_the_limit() {
        let (now, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        run_pool(7, false, 3, |_| {
            let (now, peak) = (now.clone(), peak.clone());
            async move {
                let n = now.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(n, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(20)).await;
                now.fetch_sub(1, Ordering::SeqCst);
            }
        })
        .await;
        assert_eq!(peak.load(Ordering::SeqCst), 3);
        run_pool(0, true, 2, |_| async { unreachable!("no jobs") }).await;
    }

    #[tokio::test]
    async fn dropping_the_pool_stops_the_jobs_in_flight() {
        let finished = Arc::new(AtomicUsize::new(0));
        let counter = finished.clone();
        let pool = run_pool(4, true, 2, move |_| {
            let finished = counter.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                finished.fetch_add(1, Ordering::SeqCst);
            }
        });
        let task = tokio::spawn(pool);
        tokio::time::sleep(Duration::from_millis(30)).await;
        task.abort();
        let _ = task.await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(
            finished.load(Ordering::SeqCst),
            0,
            "an aborted run goes no further"
        );
    }

    #[tokio::test]
    async fn an_unreadable_answer_is_asked_for_once_more_and_never_twice() {
        let asked = AtomicUsize::new(0);
        let ask = || {
            let n = asked.fetch_add(1, Ordering::SeqCst);
            async move { Ok(if n == 0 { "garbage" } else { "good" }.to_string()) }
        };
        let parse = |s: &str| (s == "good").then_some(7).ok_or_else(|| "bad".to_string());
        assert_eq!(ask_retrying(ask, parse).await, Ok(7));
        assert_eq!(asked.load(Ordering::SeqCst), 2);

        let asked = AtomicUsize::new(0);
        let always_bad = || {
            asked.fetch_add(1, Ordering::SeqCst);
            async { Ok("garbage".to_string()) }
        };
        assert_eq!(
            ask_retrying(always_bad, parse).await,
            Err("bad".to_string())
        );
        assert_eq!(asked.load(Ordering::SeqCst), 2, "one retry, not more");

        // A failed call is not retried: the provider said no.
        let asked = AtomicUsize::new(0);
        let failing = || {
            asked.fetch_add(1, Ordering::SeqCst);
            async { Err::<String, _>("no provider".to_string()) }
        };
        assert_eq!(
            ask_retrying(failing, parse).await,
            Err("no provider".to_string())
        );
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_prompt_goes_after_what_is_in_the_message_box() {
        let mut buf = String::new();
        append_prompt(&mut buf, "one");
        assert_eq!(buf, "one");
        append_prompt(&mut buf, "two");
        assert_eq!(buf, "one\n\ntwo");
        let mut spaces = "  \n".to_string();
        append_prompt(&mut spaces, "x");
        assert_eq!(spaces, "x");
    }
}
