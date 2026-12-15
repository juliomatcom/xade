//! A scheduled task as the dialog edits it: text fields and toggles, turned into a task (or the
//! reason it is not one yet) and back. Times are the computer's local time.

use std::path::PathBuf;

use chrono::{DateTime, Duration, Local, NaiveDate, NaiveTime, TimeZone, Timelike};
use time::OffsetDateTime;
use xade_core::schedule::{Recurrence, ScheduleValidationError, ScheduledTask, ALL_DAYS};
use xade_core::{Effort, ProviderId, ScheduleId};

const DATE_FORMAT: &str = "%Y-%m-%d";
const TIME_FORMAT: &str = "%H:%M";

/// Monday to Friday.
const WEEKDAYS: u8 = 0b0001_1111;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Once,
    Every,
    Daily,
    Weekly,
}

/// What is wrong with a form: the text of the first problem, for the line under the schedule.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Problem {
    Date,
    Time,
    Minutes,
    Workspace,
    Task(ScheduleValidationError),
}

impl Problem {
    pub(crate) fn text(&self) -> String {
        let t = &crate::i18n::t().schedules;
        match self {
            Self::Date => t.bad_date.to_owned(),
            Self::Time => t.bad_time.to_owned(),
            Self::Minutes => t.bad_minutes.to_owned(),
            Self::Workspace => t.no_workspace.to_owned(),
            Self::Task(e) => e.to_string(),
        }
    }
}

/// Everything the user edits of one task.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Form {
    pub(crate) title: String,
    pub(crate) prompt: String,
    pub(crate) enabled: bool,
    pub(crate) workspace: PathBuf,
    pub(crate) provider_id: ProviderId,
    pub(crate) model_id: String,
    pub(crate) effort: Effort,
    pub(crate) auto: bool,
    pub(crate) kind: Kind,
    /// `YYYY-MM-DD`, for a one-time task.
    pub(crate) date: String,
    /// `HH:MM`, for every kind but a repeating one.
    pub(crate) time: String,
    pub(crate) minutes: String,
    /// Weekly days, Monday is bit 0.
    pub(crate) days: u8,
}

/// The local date and time as `Local` shows them.
pub(crate) fn local(at: OffsetDateTime) -> Option<DateTime<Local>> {
    DateTime::from_timestamp(at.unix_timestamp(), 0).map(|t| t.with_timezone(&Local))
}

fn utc(at: DateTime<Local>) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp(at.timestamp()).ok()
}

/// The next full hour after `now`.
fn next_hour(now: DateTime<Local>) -> DateTime<Local> {
    let floor = now
        .with_minute(0)
        .and_then(|t| t.with_second(0))
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(now);
    floor + Duration::hours(1)
}

impl Form {
    /// A new task: on, Auto on, a one-time run at the next full hour.
    pub(crate) fn blank(
        now: DateTime<Local>,
        workspace: PathBuf,
        provider_id: ProviderId,
        model_id: String,
    ) -> Self {
        let when = next_hour(now);
        Self {
            title: String::new(),
            prompt: String::new(),
            enabled: true,
            workspace,
            provider_id,
            model_id,
            effort: Effort::Default,
            auto: true,
            kind: Kind::Once,
            date: when.format(DATE_FORMAT).to_string(),
            time: when.format(TIME_FORMAT).to_string(),
            minutes: "60".into(),
            days: WEEKDAYS,
        }
    }

    pub(crate) fn from_task(task: &ScheduledTask, now: DateTime<Local>) -> Self {
        let mut form = Self::blank(
            now,
            task.workspace_path.clone(),
            task.provider_id,
            task.model_id.clone(),
        );
        form.title.clone_from(&task.title);
        form.prompt.clone_from(&task.prompt);
        form.enabled = task.enabled;
        form.effort = task.effort;
        form.auto = task.auto_approve;
        match task.recurrence {
            Recurrence::Once { at } => {
                form.kind = Kind::Once;
                if let Some(at) = local(at) {
                    form.date = at.format(DATE_FORMAT).to_string();
                    form.time = at.format(TIME_FORMAT).to_string();
                }
            }
            Recurrence::Every { minutes } => {
                form.kind = Kind::Every;
                form.minutes = minutes.to_string();
            }
            Recurrence::Weekly { days, hour, minute } => {
                form.kind = if days & ALL_DAYS == ALL_DAYS {
                    Kind::Daily
                } else {
                    Kind::Weekly
                };
                form.days = days & ALL_DAYS;
                form.time = format!("{hour:02}:{minute:02}");
            }
        }
        form
    }

    fn time_of_day(&self) -> Result<(u8, u8), Problem> {
        let time =
            NaiveTime::parse_from_str(self.time.trim(), TIME_FORMAT).map_err(|_| Problem::Time)?;
        // Hours and minutes below 60 always fit a byte.
        Ok((time.hour() as u8, time.minute() as u8))
    }

    fn recurrence(&self) -> Result<Recurrence, Problem> {
        match self.kind {
            Kind::Once => {
                let date = NaiveDate::parse_from_str(self.date.trim(), DATE_FORMAT)
                    .map_err(|_| Problem::Date)?;
                let (hour, minute) = self.time_of_day()?;
                let naive = date
                    .and_hms_opt(u32::from(hour), u32::from(minute), 0)
                    .ok_or(Problem::Time)?;
                let at = Local
                    .from_local_datetime(&naive)
                    .earliest()
                    .and_then(utc)
                    .ok_or(Problem::Time)?;
                Ok(Recurrence::Once { at })
            }
            Kind::Every => {
                let minutes = self
                    .minutes
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| Problem::Minutes)?;
                Ok(Recurrence::Every { minutes })
            }
            Kind::Daily | Kind::Weekly => {
                let (hour, minute) = self.time_of_day()?;
                let days = if self.kind == Kind::Daily {
                    ALL_DAYS
                } else {
                    self.days & ALL_DAYS
                };
                Ok(Recurrence::Weekly { days, hour, minute })
            }
        }
    }

    /// The task this form says, kept apart from the form's own fields by `base`: the saved task
    /// whose id and run record carry over (`None` for a new one, given `id`).
    pub(crate) fn to_task(
        &self,
        base: Option<&ScheduledTask>,
        id: ScheduleId,
        now: OffsetDateTime,
    ) -> Result<ScheduledTask, Problem> {
        if self.workspace.as_os_str().is_empty() {
            return Err(Problem::Workspace);
        }
        let recurrence = self.recurrence()?;
        let task = ScheduledTask {
            id,
            title: self.title.trim().to_owned(),
            prompt: self.prompt.trim().to_owned(),
            workspace_path: self.workspace.clone(),
            provider_id: self.provider_id,
            model_id: self.model_id.clone(),
            effort: self.effort,
            auto_approve: self.auto,
            recurrence,
            enabled: self.enabled,
            created_at: base.map_or(now, |b| b.created_at),
            last_run_at: base.and_then(|b| b.last_run_at),
            last_session_id: base.and_then(|b| b.last_session_id),
            last_outcome: base.and_then(|b| b.last_outcome),
            last_error: base.and_then(|b| b.last_error.clone()),
        };
        task.validate_new(now).map_err(Problem::Task)?;
        Ok(task)
    }
}

/// Whether `days` is Monday to Friday.
fn is_weekdays(days: u8) -> bool {
    days & ALL_DAYS == WEEKDAYS
}

/// `Once · …`, `Every N min`, `Daily · HH:MM`, `Mon–Fri · HH:MM` or the days listed.
pub(crate) fn cadence(task: &ScheduledTask) -> String {
    let t = &crate::i18n::t().schedules;
    match task.recurrence {
        Recurrence::Once { at } => {
            let when =
                local(at).map_or_else(String::new, |at| at.format("%Y-%m-%d %H:%M").to_string());
            (t.cadence_once)(&when)
        }
        Recurrence::Every { minutes } => (t.cadence_every)(minutes),
        Recurrence::Weekly { days, hour, minute } => {
            let time = format!("{hour:02}:{minute:02}");
            if days & ALL_DAYS == ALL_DAYS {
                (t.cadence_daily)(&time)
            } else if is_weekdays(days) {
                (t.cadence_weekdays)(&time)
            } else {
                let names: Vec<&str> = (0..7)
                    .filter(|d| days & (1 << d) != 0)
                    .map(|d| t.day_names[d])
                    .collect();
                (t.cadence_days)(&names.join(", "), &time)
            }
        }
    }
}

/// A moment as the dialog shows it.
pub(crate) fn when(at: OffsetDateTime) -> String {
    local(at).map_or_else(String::new, |at| at.format("%Y-%m-%d %H:%M").to_string())
}

/// The first minute a task would fire after `now`; `None` when it never will.
pub(crate) fn next_run(task: &ScheduledTask, now: DateTime<Local>) -> Option<OffsetDateTime> {
    xade_runtime::next_after(task, now)
}
