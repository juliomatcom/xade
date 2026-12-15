//! Scheduled tasks: what runs, when it recurs, how an unattended run reports back. No I/O.
//! `next_after` (the recurrence math) lives in `xade-runtime`, which owns the time zone.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::ids::{ProviderId, ScheduleId, SessionId};
use crate::model::Effort;

/// The shortest `Every` interval.
pub const MIN_INTERVAL_MINUTES: u32 = 5;
/// `Weekly::days` with every weekday set: Monday is bit 0, Sunday bit 6.
pub const ALL_DAYS: u8 = 0b0111_1111;

/// Prepended to the prompt of a scheduled run, which nobody is watching.
pub const SCHEDULED_PREAMBLE: &str = "[Scheduled Run]\n\
This task runs unattended: no user is present. Do not ask clarifying questions; make reasonable \
assumptions and complete the task end to end. Finish with a concise summary of what you did \
and found.\n\
End your final message with exactly one of these tags: \
<schedule_status>success</schedule_status> when the task is done, \
<schedule_status>blocked</schedule_status> when you could not proceed without a person, or \
<schedule_status>failure</schedule_status> when it failed.\n\
[End Scheduled Run]";

const TAG_OPEN: &str = "<schedule_status>";
const TAG_CLOSE: &str = "</schedule_status>";

/// How a scheduled run ended. `Running..=Failed` belong to a session; `Missed` and `Skipped`
/// mean no session started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleStatus {
    Running,
    Success,
    Blocked,
    Failed,
    /// The app was closed past the grace window.
    Missed,
    /// The previous run was still going.
    Skipped,
}

impl ScheduleStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Success => "success",
            Self::Blocked => "blocked",
            Self::Failed => "failed",
            Self::Missed => "missed",
            Self::Skipped => "skipped",
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Option<Self> {
        Some(match s {
            "running" => Self::Running,
            "success" => Self::Success,
            "blocked" => Self::Blocked,
            "failed" => Self::Failed,
            "missed" => Self::Missed,
            "skipped" => Self::Skipped,
            _ => return None,
        })
    }

    /// True when a session ran (or is running) for it.
    pub fn is_session_status(self) -> bool {
        matches!(
            self,
            Self::Running | Self::Success | Self::Blocked | Self::Failed
        )
    }
}

/// When a task fires. Times are UTC instants, except `Weekly`, which is local wall-clock time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Recurrence {
    Once {
        #[serde(with = "time::serde::rfc3339")]
        at: OffsetDateTime,
    },
    Every {
        minutes: u32,
    },
    /// `days` is a bitmask, Monday = `1 << 0` .. Sunday = `1 << 6`; `ALL_DAYS` is daily.
    Weekly {
        days: u8,
        hour: u8,
        minute: u8,
    },
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledTask {
    pub id: ScheduleId,
    pub title: String,
    pub prompt: String,
    pub workspace_path: PathBuf,
    pub provider_id: ProviderId,
    pub model_id: String,
    #[serde(default)]
    pub effort: Effort,
    #[serde(default = "default_true")]
    pub auto_approve: bool,
    pub recurrence: Recurrence,
    pub enabled: bool,
    /// Anchors an `Every` task until its first run.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_run_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub last_session_id: Option<SessionId>,
    #[serde(default)]
    pub last_outcome: Option<ScheduleStatus>,
    #[serde(default)]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ScheduleValidationError {
    #[error("A task needs a title")]
    EmptyTitle,
    #[error("A task needs a prompt")]
    EmptyPrompt,
    #[error("A task cannot repeat more often than every {MIN_INTERVAL_MINUTES} minutes")]
    IntervalTooShort,
    #[error("Pick at least one day")]
    NoDays,
    #[error("The time of day is not valid")]
    BadTime,
    #[error("A one-time task needs a time in the future")]
    InPast,
}

impl ScheduledTask {
    /// Structural checks. A past `Once` passes, so a task loaded from disk never fails here.
    pub fn validate(&self) -> Result<(), ScheduleValidationError> {
        if self.title.trim().is_empty() {
            return Err(ScheduleValidationError::EmptyTitle);
        }
        if self.prompt.trim().is_empty() {
            return Err(ScheduleValidationError::EmptyPrompt);
        }
        match self.recurrence {
            Recurrence::Once { .. } => {}
            Recurrence::Every { minutes } if minutes < MIN_INTERVAL_MINUTES => {
                return Err(ScheduleValidationError::IntervalTooShort);
            }
            Recurrence::Every { .. } => {}
            Recurrence::Weekly { days, hour, minute } => {
                if days & ALL_DAYS == 0 {
                    return Err(ScheduleValidationError::NoDays);
                }
                if hour > 23 || minute > 59 {
                    return Err(ScheduleValidationError::BadTime);
                }
            }
        }
        Ok(())
    }

    /// `validate` plus, for an enabled `Once`, a time after `now`. For saving from the UI.
    pub fn validate_new(&self, now: OffsetDateTime) -> Result<(), ScheduleValidationError> {
        self.validate()?;
        match self.recurrence {
            Recurrence::Once { at } if self.enabled && at <= now => {
                Err(ScheduleValidationError::InPast)
            }
            _ => Ok(()),
        }
    }
}

/// Byte ranges of `text` inside fenced code blocks and inline code spans.
fn code_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut fenced_from: Option<usize> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let end = offset + line.len();
        if line.trim_start().starts_with("```") {
            match fenced_from.take() {
                Some(from) => ranges.push((from, end)),
                None => fenced_from = Some(offset),
            }
        } else if fenced_from.is_none() {
            inline_code_ranges(line, offset, &mut ranges);
        }
        offset = end;
    }
    if let Some(from) = fenced_from {
        ranges.push((from, text.len()));
    }
    ranges
}

/// A run of `n` backticks opens a span closed by the next run of exactly `n`; one line at most,
/// so a stray backtick cannot swallow the rest of the message.
fn inline_code_ranges(line: &str, base: usize, out: &mut Vec<(usize, usize)>) {
    let bytes = line.as_bytes();
    let run_at = |from: usize| bytes[from..].iter().take_while(|b| **b == b'`').count();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }
        let n = run_at(i);
        let mut j = i + n;
        let mut closed = None;
        while j < bytes.len() {
            if bytes[j] == b'`' {
                let m = run_at(j);
                if m == n {
                    closed = Some(j + m);
                    break;
                }
                j += m;
            } else {
                j += 1;
            }
        }
        match closed {
            Some(end) => {
                out.push((base + i, base + end));
                i = end;
            }
            None => i += n,
        }
    }
}

struct StatusTag<'a> {
    start: usize,
    end: usize,
    body: &'a str,
}

/// Every complete `<schedule_status>` tag outside code, in order. ASCII lowercasing keeps byte
/// offsets, so positions found in the lowered copy index `text`.
fn status_tags(text: &str) -> Vec<StatusTag<'_>> {
    let lower = text.to_ascii_lowercase();
    let code = code_ranges(text);
    let in_code = |a: usize, b: usize| code.iter().any(|&(from, to)| a < to && from < b);
    let mut tags = Vec::new();
    let mut at = 0;
    while let Some(found) = lower[at..].find(TAG_OPEN) {
        let start = at + found;
        let body_start = start + TAG_OPEN.len();
        let Some(close) = lower[body_start..].find(TAG_CLOSE) else {
            break;
        };
        let end = body_start + close + TAG_CLOSE.len();
        if in_code(start, end) {
            at = body_start;
            continue;
        }
        tags.push(StatusTag {
            start,
            end,
            body: text[body_start..body_start + close].trim(),
        });
        at = end;
    }
    tags
}

/// The status in the last `<schedule_status>` tag outside code. An unknown value is `None`;
/// an earlier valid tag does not stand in for it.
pub fn parse_schedule_status(text: &str) -> Option<ScheduleStatus> {
    let tag = status_tags(text).pop()?;
    match tag.body.to_ascii_lowercase().as_str() {
        "success" => Some(ScheduleStatus::Success),
        "blocked" => Some(ScheduleStatus::Blocked),
        "failure" | "failed" => Some(ScheduleStatus::Failed),
        _ => None,
    }
}

/// `text` without its `<schedule_status>` tags outside code, trailing space trimmed when one
/// went. For display only; stored messages keep the tag.
pub fn strip_schedule_status(text: &str) -> String {
    let tags = status_tags(text);
    if tags.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for tag in &tags {
        out.push_str(&text[at..tag.start]);
        at = tag.end;
    }
    out.push_str(&text[at..]);
    out.truncate(out.trim_end().len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::format_description::well_known::Rfc3339;

    fn at(rfc3339: &str) -> OffsetDateTime {
        OffsetDateTime::parse(rfc3339, &Rfc3339).unwrap()
    }

    fn task(recurrence: Recurrence) -> ScheduledTask {
        ScheduledTask {
            id: ScheduleId(uuid::Uuid::nil()),
            title: "Nightly".into(),
            prompt: "Run the tests".into(),
            workspace_path: PathBuf::from("/tmp/repo"),
            provider_id: ProviderId::Claude,
            model_id: "m".into(),
            effort: Effort::High,
            auto_approve: true,
            recurrence,
            enabled: true,
            created_at: at("2026-05-01T08:00:00Z"),
            last_run_at: None,
            last_session_id: None,
            last_outcome: None,
            last_error: None,
        }
    }

    #[test]
    fn a_task_round_trips_through_json() {
        let mut full = task(Recurrence::Weekly {
            days: 0b0010101,
            hour: 9,
            minute: 30,
        });
        full.last_run_at = Some(at("2026-05-04T09:30:00Z"));
        full.last_session_id = Some(SessionId::new());
        full.last_outcome = Some(ScheduleStatus::Blocked);
        full.last_error = Some("no network".into());
        for t in [
            task(Recurrence::Once {
                at: at("2026-06-01T12:00:00Z"),
            }),
            task(Recurrence::Every { minutes: 15 }),
            full,
        ] {
            let json = serde_json::to_string(&t).unwrap();
            assert_eq!(serde_json::from_str::<ScheduledTask>(&json).unwrap(), t);
        }
    }

    #[test]
    fn the_file_shape_is_stable() {
        let json = serde_json::to_value(task(Recurrence::Once {
            at: at("2026-06-01T12:00:00Z"),
        }))
        .unwrap();
        assert_eq!(
            json["recurrence"],
            serde_json::json!({"kind": "once", "at": "2026-06-01T12:00:00Z"})
        );
        assert_eq!(json["created_at"], "2026-05-01T08:00:00Z");
        assert_eq!(
            serde_json::to_value(ScheduleStatus::Missed).unwrap(),
            "missed"
        );
    }

    #[test]
    fn missing_optional_fields_take_their_defaults() {
        let json = r#"{"id":"00000000-0000-0000-0000-000000000000","title":"t","prompt":"p",
            "workspace_path":"/w","provider_id":"codex","model_id":"m",
            "recurrence":{"kind":"every","minutes":30},"enabled":false,
            "created_at":"2026-05-01T08:00:00Z","future_field":1}"#;
        let read: ScheduledTask = serde_json::from_str(json).unwrap();
        assert!(read.auto_approve);
        assert_eq!(read.effort, Effort::Default);
        assert_eq!(read.last_run_at, None);
        assert_eq!(read.last_outcome, None);
    }

    #[test]
    fn statuses_know_their_names_and_sessions() {
        for s in [
            ScheduleStatus::Running,
            ScheduleStatus::Success,
            ScheduleStatus::Blocked,
            ScheduleStatus::Failed,
            ScheduleStatus::Missed,
            ScheduleStatus::Skipped,
        ] {
            assert_eq!(ScheduleStatus::from_str(s.as_str()), Some(s));
            assert_eq!(
                s.is_session_status(),
                !matches!(s, ScheduleStatus::Missed | ScheduleStatus::Skipped)
            );
        }
        assert_eq!(ScheduleStatus::from_str("done"), None);
    }

    #[test]
    fn validation_checks_text_and_recurrence() {
        let ok = task(Recurrence::Every { minutes: 5 });
        assert_eq!(ok.validate(), Ok(()));

        let mut blank_title = ok.clone();
        blank_title.title = "  ".into();
        assert_eq!(
            blank_title.validate(),
            Err(ScheduleValidationError::EmptyTitle)
        );
        let mut blank_prompt = ok.clone();
        blank_prompt.prompt = "\n".into();
        assert_eq!(
            blank_prompt.validate(),
            Err(ScheduleValidationError::EmptyPrompt)
        );

        let weekly = |days, hour, minute| task(Recurrence::Weekly { days, hour, minute });
        for (bad, why) in [
            (
                task(Recurrence::Every { minutes: 4 }),
                ScheduleValidationError::IntervalTooShort,
            ),
            (weekly(0, 9, 0), ScheduleValidationError::NoDays),
            (weekly(0b1000_0000, 9, 0), ScheduleValidationError::NoDays),
            (weekly(ALL_DAYS, 24, 0), ScheduleValidationError::BadTime),
            (weekly(ALL_DAYS, 9, 60), ScheduleValidationError::BadTime),
        ] {
            assert_eq!(bad.validate(), Err(why));
        }
        assert_eq!(weekly(ALL_DAYS, 23, 59).validate(), Ok(()));
        assert_eq!(weekly(1 << 6, 0, 0).validate(), Ok(()));
    }

    #[test]
    fn a_past_once_loads_but_is_not_saved_enabled() {
        let now = at("2026-06-01T12:00:00Z");
        let mut once = task(Recurrence::Once {
            at: at("2026-06-01T11:00:00Z"),
        });
        assert_eq!(once.validate(), Ok(()));
        assert_eq!(once.validate_new(now), Err(ScheduleValidationError::InPast));
        once.enabled = false;
        assert_eq!(once.validate_new(now), Ok(()));
        once.enabled = true;
        once.recurrence = Recurrence::Once {
            at: at("2026-06-01T12:01:00Z"),
        };
        assert_eq!(once.validate_new(now), Ok(()));
    }

    #[test]
    fn the_preamble_names_all_three_tags() {
        for tag in ["success", "blocked", "failure"] {
            assert!(
                SCHEDULED_PREAMBLE.contains(&format!("<schedule_status>{tag}</schedule_status>"))
            );
        }
        assert!(SCHEDULED_PREAMBLE.starts_with("[Scheduled Run]"));
    }

    #[test]
    fn the_last_status_tag_wins() {
        assert_eq!(parse_schedule_status("done"), None);
        assert_eq!(
            parse_schedule_status("All good.\n<schedule_status>success</schedule_status>"),
            Some(ScheduleStatus::Success)
        );
        assert_eq!(
            parse_schedule_status(
                "<schedule_status>success</schedule_status> then \
                 <schedule_status>blocked</schedule_status>"
            ),
            Some(ScheduleStatus::Blocked)
        );
        for (body, status) in [
            ("FAILURE", ScheduleStatus::Failed),
            (" Failed ", ScheduleStatus::Failed),
            ("\nSuccess\n", ScheduleStatus::Success),
        ] {
            assert_eq!(
                parse_schedule_status(&format!("x <Schedule_Status>{body}</SCHEDULE_STATUS>")),
                Some(status)
            );
        }
        // An unknown value or an unclosed tag reports nothing; an earlier tag does not stand in.
        assert_eq!(
            parse_schedule_status(
                "<schedule_status>success</schedule_status> <schedule_status>maybe</schedule_status>"
            ),
            None
        );
        assert_eq!(parse_schedule_status("<schedule_status>success"), None);
    }

    #[test]
    fn a_tag_in_code_is_not_a_status() {
        let fenced = "Use this:\n```\n<schedule_status>success</schedule_status>\n```\nended";
        assert_eq!(parse_schedule_status(fenced), None);
        let inline = "End with `<schedule_status>success</schedule_status>` when done.";
        assert_eq!(parse_schedule_status(inline), None);
        let double = "``<schedule_status>success</schedule_status>`` here";
        assert_eq!(parse_schedule_status(double), None);
        let unclosed_fence = "```\n<schedule_status>success</schedule_status>";
        assert_eq!(parse_schedule_status(unclosed_fence), None);

        // The real tag after the code one is the one that counts.
        let both = "```\n<schedule_status>success</schedule_status>\n```\n\
                    <schedule_status>failure</schedule_status>";
        assert_eq!(parse_schedule_status(both), Some(ScheduleStatus::Failed));
        // A lone backtick does not hide a later tag.
        let stray = "it`s fine\n<schedule_status>success</schedule_status>";
        assert_eq!(parse_schedule_status(stray), Some(ScheduleStatus::Success));
    }

    #[test]
    fn stripping_removes_only_tags_outside_code() {
        assert_eq!(strip_schedule_status("plain"), "plain");
        assert_eq!(
            strip_schedule_status("Report.\n\n<schedule_status>success</schedule_status>\n"),
            "Report."
        );
        assert_eq!(
            strip_schedule_status("a <schedule_status>blocked</schedule_status> b"),
            "a  b"
        );
        let kept = "Use `<schedule_status>success</schedule_status>`:\n```\n\
                    <schedule_status>failure</schedule_status>\n```";
        assert_eq!(strip_schedule_status(kept), kept);
        assert_eq!(
            strip_schedule_status(
                "```\n<schedule_status>x</schedule_status>\n```\n<SCHEDULE_STATUS>success</SCHEDULE_STATUS>"
            ),
            "```\n<schedule_status>x</schedule_status>\n```"
        );
        // Non-ASCII text keeps its offsets.
        assert_eq!(
            strip_schedule_status("İstanbul ✓ <schedule_status>success</schedule_status>"),
            "İstanbul ✓"
        );
    }
}
