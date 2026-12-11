//! Diff review: another provider reads a session's uncommitted changes in a throwaway turn and its
//! answer is posted into the session. Runs in its own task so the manager loop never waits on a
//! provider; the manager stores the answer when the task reports back.

use std::path::PathBuf;
use std::sync::Arc;

use time::OffsetDateTime;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::watch;
use uuid::Uuid;
use xade_core::{AgentProvider, Effort, Message, ProviderId, Role, SessionId, SpawnConfig};
use xade_store::{StoreReader, WriterHandle};

use crate::git::git_working_tree_diff;
use crate::throwaway::{extract, supported_effort, ExtractError, Throwaway, Throwaways};
use crate::{flush, AppEvent};

/// `Message::tool_name` of a review posted into a session by a guest provider.
pub const DIFF_REVIEW_TOOL: &str = "diff_review";

/// Most of the diff the reviewer is shown.
const MAX_DIFF_BYTES: usize = 100_000;
/// The latest user prompts included, and their total size, so the reviewer knows the intent.
const MAX_PROMPTS: usize = 6;
const MAX_PROMPT_BYTES: usize = 4096;

/// A finished review on its way into a session: stored as an assistant message, and given to the
/// session's own provider with the user's next message.
#[derive(Debug, Clone)]
pub(crate) struct GuestReview {
    pub reviewer: ProviderId,
    /// The reviewer's display name, for the block its provider is given.
    pub reviewer_name: String,
    /// The review without its suggested prompt.
    pub text: String,
    pub suggested_prompt: Option<String>,
}

/// What a review task reports to the manager: `run` is the manager's id for this review, so the
/// report of a cancelled one is never taken for a newer one's.
pub(crate) struct ReviewDone {
    pub session_id: SessionId,
    pub run: u64,
    pub reviewer: ProviderId,
    /// The review text, or a message ready to show.
    pub result: Result<String, String>,
}

pub(crate) struct ReviewJob {
    pub providers: Vec<Arc<dyn AgentProvider>>,
    pub writer: WriterHandle,
    pub reader: StoreReader,
    /// Where the throwaway's marker goes; `None` leaves none.
    pub dir: Option<PathBuf>,
    pub events: UnboundedSender<AppEvent>,
    pub throwaways: Throwaways,
    /// The session's folder: what is reviewed, and where the reviewer runs.
    pub cwd: PathBuf,
    /// The reviewer's model and effort as the user picked them; `None` falls back to the
    /// reviewer's last choice, then its default.
    pub model_id: Option<String>,
    pub effort: Option<Effort>,
    /// Turns true when this review is cancelled or the app shuts down.
    pub cancel: watch::Receiver<bool>,
    pub done: UnboundedSender<ReviewDone>,
}

/// Reports `Err` for its review on drop unless the review's own result was sent: a panicking or
/// aborted task must still end the window's "reviewing" state.
struct EndGuard {
    session_id: SessionId,
    run: u64,
    reviewer: ProviderId,
    done: UnboundedSender<ReviewDone>,
    sent: bool,
}

impl EndGuard {
    fn send(&mut self, result: Result<String, String>) {
        self.sent = true;
        let _ = self.done.send(ReviewDone {
            session_id: self.session_id,
            run: self.run,
            reviewer: self.reviewer,
            result,
        });
    }
}

impl Drop for EndGuard {
    fn drop(&mut self) {
        if !self.sent {
            self.send(Err(
                "Could not review the changes: the review stopped unexpectedly".into(),
            ));
        }
    }
}

impl ReviewJob {
    /// Runs the review and reports exactly once through `done`.
    pub(crate) async fn run_and_report(
        self,
        session_id: SessionId,
        run: u64,
        reviewer: ProviderId,
    ) {
        let mut end = EndGuard {
            session_id,
            run,
            reviewer,
            done: self.done.clone(),
            sent: false,
        };
        let result = self.run(session_id, reviewer).await;
        end.send(result);
    }

    async fn run(self, session_id: SessionId, reviewer: ProviderId) -> Result<String, String> {
        let provider = self
            .providers
            .iter()
            .find(|p| p.id() == reviewer)
            .cloned()
            .ok_or("That provider is not available.")?;
        // Before any provider starts: nothing to review is not worth a conversation.
        let diff = git_working_tree_diff(&self.cwd, MAX_DIFF_BYTES)
            .await
            .map_err(|e| format!("Could not review the changes: {e}."))?;
        // A live actor's latest messages may still be queued in the writer.
        flush(&self.writer).await;
        let prompts = match self.reader.load_session(session_id).await {
            Ok((_, messages)) => user_prompts(&messages),
            // A session with no message yet has no row: the diff alone is reviewed.
            Err(e) => {
                tracing::debug!(error = %e, "diff review: no stored history");
                Vec::new()
            }
        };
        let (model_id, effort) = match self.model_id.clone() {
            Some(model) => (model, self.effort.unwrap_or(Effort::Default)),
            None => match self.reader.last_model_choice(reviewer).await {
                Ok(Some((model, effort, _))) => (model, self.effort.unwrap_or(effort)),
                Ok(None) => (
                    provider.default_model(),
                    self.effort.unwrap_or(Effort::Default),
                ),
                Err(e) => {
                    tracing::warn!(error = %e, "diff review: could not read the model choice");
                    (
                        provider.default_model(),
                        self.effort.unwrap_or(Effort::Default),
                    )
                }
            },
        };
        let cfg = SpawnConfig {
            cwd: self.cwd.clone(),
            effort: supported_effort(provider.as_ref(), &model_id, effort),
            model_id,
            auto_mode: false,
            resume: None,
            computer_use: None,
        };
        let throwaway = Throwaway {
            provider: reviewer,
            owner: SessionId::new(),
            dir: self.dir.clone(),
            throwaways: self.throwaways.clone(),
            events: self.events.clone(),
        };
        let prompt = review_prompt(&prompts, &diff);
        extract(provider, cfg, prompt, self.cancel.clone(), throwaway)
            .await
            .map_err(|e| match e {
                ExtractError::Cancelled => "The review was cancelled.".to_string(),
                e => format!("Could not review the changes: {e}."),
            })
    }
}

/// The review as a message of `session_id`, written by `reviewer`.
pub(crate) fn guest_message(
    session_id: SessionId,
    seq: i64,
    reviewer: ProviderId,
    text: String,
) -> Message {
    Message {
        id: Uuid::new_v4(),
        session_id,
        seq,
        role: Role::Assistant,
        content_text: text,
        thinking_text: None,
        tool_name: Some(DIFF_REVIEW_TOOL.into()),
        tool_use_id: None,
        tool_payload_json: None,
        is_error: false,
        created_at: OffsetDateTime::now_utc(),
        provider_id: Some(reviewer),
        sender_handle: None,
    }
}

const PROMPT_OPEN: &str = "<suggested_prompt>";
const PROMPT_CLOSE: &str = "</suggested_prompt>";

/// Splits the last `<suggested_prompt>` block off a review: the review without it, and the prompt
/// (`None` when there is no complete block or it is empty). A reply that is nothing but the block
/// stays whole, so there is always something to show.
pub(crate) fn split_suggested_prompt(raw: &str) -> (String, Option<String>) {
    let whole = || (raw.trim().to_string(), None);
    let Some(close) = raw.rfind(PROMPT_CLOSE) else {
        return whole();
    };
    let Some(open) = raw[..close].rfind(PROMPT_OPEN) else {
        return whole();
    };
    let prompt = raw[open + PROMPT_OPEN.len()..close].trim();
    let review = format!("{}{}", &raw[..open], &raw[close + PROMPT_CLOSE.len()..]);
    let review = review.trim();
    if review.is_empty() {
        return whole();
    }
    (
        review.to_string(),
        (!prompt.is_empty()).then(|| prompt.to_string()),
    )
}

/// The reviews the session's provider is given in front of the user's next message, as
/// `(reviewer name, review text)`; `None` when there are none.
pub(crate) fn guest_review_context(reviews: &[(String, String)]) -> Option<String> {
    if reviews.is_empty() {
        return None;
    }
    let blocks: Vec<String> = reviews
        .iter()
        .map(|(name, text)| {
            format!("<guest_diff_review reviewer=\"{name}\">\n{text}\n</guest_diff_review>")
        })
        .collect();
    Some(blocks.join("\n"))
}

/// The last few non-empty user prompts, oldest first, within a small total size: the intent of
/// the changes. The newest are kept when they do not all fit.
fn user_prompts(messages: &[Message]) -> Vec<String> {
    let mut room = MAX_PROMPT_BYTES;
    let mut out = Vec::new();
    for m in messages.iter().rev().filter(|m| m.role == Role::User) {
        let text = m.content_text.trim();
        if text.is_empty() {
            continue;
        }
        if out.len() == MAX_PROMPTS || room == 0 {
            break;
        }
        let mut end = text.len().min(room);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        room -= end;
        out.push(text[..end].to_string());
    }
    out.reverse();
    out
}

/// Everything the reviewer needs, inline: no files, so no CLI has anything to ask permission for.
fn review_prompt(prompts: &[String], diff: &str) -> String {
    let mut out = String::from(
        "You are reviewing uncommitted code changes made in a coding session. Everything you \
         need is below: do not run commands or edit anything.\n\n",
    );
    if !prompts.is_empty() {
        out.push_str("The user asked for (oldest first):\n<requests>\n");
        for (i, p) in prompts.iter().enumerate() {
            out.push_str(&format!("{}. {p}\n", i + 1));
        }
        out.push_str("</requests>\n\n");
    }
    out.push_str("The changes, as a unified diff:\n<diff>\n");
    out.push_str(diff);
    if !diff.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(
        "</diff>\n\n\
         Write a concise code review with these sections:\n\
         - Bugs and correctness\n\
         - Edge cases and security\n\
         - Verdict: one or two sentences on whether this is ready, or what must change first.\n\
         Cite `file:line` for every finding. Skip minor style nits. Write \"None found\" for a \
         section with nothing to report.\n\
         If you found issues worth fixing, end your reply with a concise, actionable prompt for \
         the coding agent that made these changes, wrapped in <suggested_prompt> and \
         </suggested_prompt> tags. If nothing needs to change, leave the tags out.",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(text: &str) -> Message {
        let mut m = guest_message(SessionId::new(), 1, ProviderId::Claude, text.into());
        m.role = Role::User;
        m.tool_name = None;
        m.provider_id = None;
        m
    }

    #[test]
    fn prompts_keep_the_newest_oldest_first_and_skip_blanks() {
        let mut messages: Vec<Message> = (1..=8).map(|i| user(&format!("ask {i}"))).collect();
        messages.insert(3, user("   "));
        let mut reply = user("an answer");
        reply.role = Role::Assistant;
        messages.push(reply);
        let prompts = user_prompts(&messages);
        let expected: Vec<String> = (3..=8).map(|i| format!("ask {i}")).collect();
        assert_eq!(prompts, expected);
    }

    #[test]
    fn prompts_are_capped_on_a_char_boundary() {
        let long = user(&"é".repeat(5000));
        let prompts = user_prompts(&[long]);
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0].len() <= MAX_PROMPT_BYTES);
        assert!(prompts[0].chars().all(|c| c == 'é'));
        // Once the budget is spent, older prompts are dropped.
        let prompts = user_prompts(&[user("old"), long_prompt()]);
        assert_eq!(prompts.len(), 1);
    }

    fn long_prompt() -> Message {
        user(&"x".repeat(MAX_PROMPT_BYTES))
    }

    #[test]
    fn the_prompt_holds_the_requests_and_the_diff_and_no_file_mention() {
        let prompt = review_prompt(&["fix the bug".into()], "diff --git a/x b/x\n+y");
        assert!(prompt.contains("1. fix the bug"));
        assert!(prompt.contains("<diff>\ndiff --git a/x b/x\n+y\n</diff>"));
        assert!(prompt.contains("Bugs and correctness") && prompt.contains("Verdict"));
        assert!(prompt.contains("<suggested_prompt>"));
        assert!(!prompt.contains('@'));
        // No prompts: no requests block.
        assert!(!review_prompt(&[], "d\n").contains("<requests>"));
    }

    #[test]
    fn the_review_message_is_the_reviewers_with_the_tool_tag() {
        let m = guest_message(SessionId::new(), 7, ProviderId::Codex, "ok".into());
        assert_eq!(m.role, Role::Assistant);
        assert_eq!(m.tool_name.as_deref(), Some(DIFF_REVIEW_TOOL));
        assert_eq!(m.provider_id, Some(ProviderId::Codex));
        assert_eq!(m.seq, 7);
    }

    #[test]
    fn the_last_suggested_prompt_is_split_off_the_review() {
        let (review, prompt) = split_suggested_prompt(
            "Bug in a.rs:3.\n\nVerdict: fix it.\n\n<suggested_prompt>\n  Fix the off-by-one in a.rs.\n</suggested_prompt>\n",
        );
        assert_eq!(review, "Bug in a.rs:3.\n\nVerdict: fix it.");
        assert_eq!(prompt.as_deref(), Some("Fix the off-by-one in a.rs."));
    }

    #[test]
    fn only_the_last_complete_block_counts_and_text_after_it_stays() {
        let raw = "Say <suggested_prompt>a</suggested_prompt> then more.\n<suggested_prompt>b</suggested_prompt>\nPS.";
        let (review, prompt) = split_suggested_prompt(raw);
        assert_eq!(prompt.as_deref(), Some("b"));
        assert_eq!(
            review,
            "Say <suggested_prompt>a</suggested_prompt> then more.\n\nPS."
        );
    }

    #[test]
    fn no_block_an_open_block_or_an_empty_one_gives_no_prompt() {
        assert_eq!(
            split_suggested_prompt("  Looks good.\n"),
            ("Looks good.".to_string(), None)
        );
        let open = "Looks off. <suggested_prompt>never closed";
        assert_eq!(split_suggested_prompt(open), (open.to_string(), None));
        assert_eq!(
            split_suggested_prompt("Fine.\n<suggested_prompt>  \n</suggested_prompt>"),
            ("Fine.".to_string(), None)
        );
        // Closing tag before the opening one is not a block.
        let swapped = "x </suggested_prompt> y <suggested_prompt>";
        assert_eq!(split_suggested_prompt(swapped), (swapped.to_string(), None));
    }

    #[test]
    fn a_reply_that_is_only_the_block_is_kept_whole() {
        let raw = "<suggested_prompt>Do it.</suggested_prompt>";
        assert_eq!(split_suggested_prompt(raw), (raw.to_string(), None));
    }

    #[test]
    fn the_context_block_names_each_reviewer() {
        assert_eq!(guest_review_context(&[]), None);
        let ctx = guest_review_context(&[
            ("Codex".into(), "one".into()),
            ("Grok".into(), "two".into()),
        ])
        .unwrap();
        assert_eq!(
            ctx,
            "<guest_diff_review reviewer=\"Codex\">\none\n</guest_diff_review>\n<guest_diff_review reviewer=\"Grok\">\ntwo\n</guest_diff_review>"
        );
    }
}
