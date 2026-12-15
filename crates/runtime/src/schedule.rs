//! Scheduled tasks: when one fires next (pure; the caller passes `now` in its time zone) and the
//! file they are kept in. The store is blocking: call it off the UI thread and async workers.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Datelike, Days, NaiveDate, NaiveDateTime, TimeZone};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use xade_core::schedule::{Recurrence, ScheduledTask, MIN_INTERVAL_MINUTES};

use crate::fsutil;

const FILE_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum ScheduleStoreError {
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{}: not a valid schedules file: {source}", path.display())]
    Corrupt {
        path: PathBuf,
        source: serde_json::Error,
    },
}

#[derive(Serialize, Deserialize)]
struct ScheduleFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    tasks: Vec<ScheduledTask>,
}

/// The scheduled tasks, kept in one JSON file (`<data dir>/schedules.json`). A change is a whole
/// file written to a sibling and renamed over it, so a crash leaves the old or the new one.
/// The caller serializes read-modify-write cycles.
#[derive(Debug, Clone)]
pub struct ScheduleStore {
    path: PathBuf,
}

impl ScheduleStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every task; a missing file has none. A file that is not valid is an error, never
    /// silently emptied, so the next save cannot erase it.
    pub fn load(&self) -> Result<Vec<ScheduledTask>, ScheduleStoreError> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(ScheduleStoreError::Io {
                    path: self.path.clone(),
                    source,
                })
            }
        };
        serde_json::from_str::<ScheduleFile>(&text)
            .map(|file| file.tasks)
            .map_err(|source| ScheduleStoreError::Corrupt {
                path: self.path.clone(),
                source,
            })
    }

    /// Replaces the file with `tasks`, creating its folder.
    pub fn save_all(&self, tasks: &[ScheduledTask]) -> Result<(), ScheduleStoreError> {
        let io_err = |source| ScheduleStoreError::Io {
            path: self.path.clone(),
            source,
        };
        let file = ScheduleFile {
            version: FILE_VERSION,
            tasks: tasks.to_vec(),
        };
        let mut text = serde_json::to_string_pretty(&file)
            .map_err(|e| io_err(io::Error::new(io::ErrorKind::InvalidData, e)))?;
        text.push('\n');
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io_err)?;
        }
        fsutil::replace(&self.path, &text).map_err(io_err)
    }
}

/// How late a due run may still start; past it the run is `Missed`.
pub const GRACE_WINDOW: Duration = Duration::from_secs(120);

/// True when `due` has passed by no more than `GRACE_WINDOW`.
pub fn within_grace(due: OffsetDateTime, now: OffsetDateTime) -> bool {
    now >= due && now - due <= GRACE_WINDOW
}

/// The first time after `now` the task fires, or `None` when it never will (disabled, or a
/// `Once` already past). An `Every` task counts from its last run, or its creation.
pub fn next_after<Tz: TimeZone>(task: &ScheduledTask, now: DateTime<Tz>) -> Option<OffsetDateTime> {
    if !task.enabled {
        return None;
    }
    let now_utc = to_utc(&now)?;
    match task.recurrence {
        Recurrence::Once { at } => (at > now_utc).then_some(at),
        Recurrence::Every { minutes } => {
            let interval = time::Duration::minutes(i64::from(minutes.max(MIN_INTERVAL_MINUTES)));
            let anchor = task.last_run_at.unwrap_or(task.created_at);
            let first = anchor.checked_add(interval)?;
            if first > now_utc {
                return Some(first);
            }
            let skipped = (now_utc - anchor).whole_nanoseconds() / interval.whole_nanoseconds();
            let k = i32::try_from(skipped.checked_add(1)?).ok()?;
            anchor.checked_add(interval.checked_mul(k)?)
        }
        Recurrence::Weekly { days, hour, minute } => {
            let today = now.date_naive();
            // A week and a day: the same weekday next week still lies after a late `now`.
            (0..=7u64)
                .filter_map(|ahead| today.checked_add_days(Days::new(ahead)))
                .filter(|date| days & (1 << date.weekday().num_days_from_monday()) != 0)
                .filter_map(|date| local_instant(&now.timezone(), date, hour, minute))
                .find(|at| *at > now_utc)
        }
    }
}

pub(crate) fn to_utc<Tz: TimeZone>(at: &DateTime<Tz>) -> Option<OffsetDateTime> {
    let secs = OffsetDateTime::from_unix_timestamp(at.timestamp()).ok()?;
    Some(secs + time::Duration::nanoseconds(i64::from(at.timestamp_subsec_nanos())))
}

/// `date` at `hour:minute` local time as a UTC instant. An hour that happens twice takes the
/// first; one skipped by a clock change moves an hour later.
fn local_instant<Tz: TimeZone>(
    tz: &Tz,
    date: NaiveDate,
    hour: u8,
    minute: u8,
) -> Option<OffsetDateTime> {
    let wanted: NaiveDateTime = date.and_hms_opt(u32::from(hour), u32::from(minute), 0)?;
    let local = tz.from_local_datetime(&wanted).earliest().or_else(|| {
        let shifted = wanted.checked_add_signed(chrono::Duration::hours(1))?;
        tz.from_local_datetime(&shifted).earliest()
    })?;
    to_utc(&local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, LocalResult, NaiveDateTime, Offset, Utc};
    use std::fmt;
    use time::format_description::well_known::Rfc3339;
    use xade_core::schedule::ALL_DAYS;
    use xade_core::{Effort, ProviderId, ScheduleId};

    fn at(rfc3339: &str) -> OffsetDateTime {
        OffsetDateTime::parse(rfc3339, &Rfc3339).unwrap()
    }

    fn utc(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339).unwrap().to_utc()
    }

    fn task(recurrence: Recurrence) -> ScheduledTask {
        ScheduledTask {
            id: ScheduleId::new(),
            title: "t".into(),
            prompt: "p".into(),
            workspace_path: "/w".into(),
            provider_id: ProviderId::Claude,
            model_id: "m".into(),
            effort: Effort::Default,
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

    fn weekly(days: u8, hour: u8, minute: u8) -> ScheduledTask {
        task(Recurrence::Weekly { days, hour, minute })
    }

    const MON: u8 = 1 << 0;
    const WED: u8 = 1 << 2;
    const SUN: u8 = 1 << 6;

    /// A zone shaped like US Eastern for 2026, so the clock-change tests never read the host's:
    /// UTC-5, UTC-4 from 2026-03-08 07:00Z (02:00 jumps to 03:00) until 2026-11-01 06:00Z
    /// (02:00 falls back to 01:00).
    #[derive(Clone, Copy, Debug)]
    struct TestZone;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct TestOffset(i32);

    impl Offset for TestOffset {
        fn fix(&self) -> FixedOffset {
            FixedOffset::east_opt(self.0).unwrap()
        }
    }

    impl fmt::Display for TestOffset {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.fix().fmt(f)
        }
    }

    const STANDARD: TestOffset = TestOffset(-5 * 3600);
    const DAYLIGHT: TestOffset = TestOffset(-4 * 3600);
    const SPRING_FORWARD_UTC: i64 = 1_772_953_200; // 2026-03-08T07:00:00Z
    const FALL_BACK_UTC: i64 = 1_793_512_800; // 2026-11-01T06:00:00Z

    fn offset_at(utc_secs: i64) -> TestOffset {
        if (SPRING_FORWARD_UTC..FALL_BACK_UTC).contains(&utc_secs) {
            DAYLIGHT
        } else {
            STANDARD
        }
    }

    impl TimeZone for TestZone {
        type Offset = TestOffset;

        fn from_offset(_: &TestOffset) -> Self {
            TestZone
        }

        fn offset_from_local_date(&self, local: &NaiveDate) -> LocalResult<TestOffset> {
            match local.and_hms_opt(12, 0, 0) {
                Some(noon) => self.offset_from_local_datetime(&noon),
                None => LocalResult::None,
            }
        }

        fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> LocalResult<TestOffset> {
            let wall = local.and_utc().timestamp();
            let fits: Vec<TestOffset> = [DAYLIGHT, STANDARD]
                .into_iter()
                .filter(|o| offset_at(wall - i64::from(o.0)) == *o)
                .collect();
            match fits.as_slice() {
                [] => LocalResult::None,
                [one] => LocalResult::Single(*one),
                // Daylight first: the earlier instant.
                [first, second, ..] => LocalResult::Ambiguous(*first, *second),
            }
        }

        fn offset_from_utc_date(&self, utc: &NaiveDate) -> TestOffset {
            offset_at(utc.and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp())
        }

        fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> TestOffset {
            offset_at(utc.and_utc().timestamp())
        }
    }

    fn zoned(rfc3339: &str) -> DateTime<TestZone> {
        utc(rfc3339).with_timezone(&TestZone)
    }

    fn store_in(dir: &tempfile::TempDir) -> ScheduleStore {
        ScheduleStore::new(dir.path().join("data").join("schedules.json"))
    }

    #[test]
    fn a_missing_file_holds_no_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(&dir);
        assert!(store.load().unwrap().is_empty());
        assert_eq!(store.path(), dir.path().join("data").join("schedules.json"));
    }

    #[test]
    fn saved_tasks_load_back_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(&dir);
        let mut second = weekly(MON | SUN, 9, 30);
        second.title = "Weekly".into();
        second.last_run_at = Some(at("2026-05-04T09:30:00Z"));
        let tasks = vec![task(Recurrence::Every { minutes: 15 }), second];
        store.save_all(&tasks).unwrap();
        assert_eq!(store.load().unwrap(), tasks);

        let text = std::fs::read_to_string(store.path()).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["version"], 1);
        assert_eq!(json["tasks"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_save_replaces_the_file_and_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(&dir);
        store
            .save_all(&[task(Recurrence::Every { minutes: 5 })])
            .unwrap();
        let kept = weekly(ALL_DAYS, 8, 0);
        store.save_all(std::slice::from_ref(&kept)).unwrap();
        assert_eq!(store.load().unwrap(), [kept]);
        store.save_all(&[]).unwrap();
        assert!(store.load().unwrap().is_empty());
        let names: Vec<_> = std::fs::read_dir(dir.path().join("data"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["schedules.json"]);
    }

    #[test]
    fn a_corrupt_file_is_an_error_and_survives_a_failed_load() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(&dir);
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        std::fs::write(store.path(), "{ not json").unwrap();
        assert!(matches!(
            store.load(),
            Err(ScheduleStoreError::Corrupt { .. })
        ));
        assert_eq!(std::fs::read_to_string(store.path()).unwrap(), "{ not json");
    }

    #[test]
    fn a_file_missing_its_keys_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(&dir);
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        std::fs::write(store.path(), "{}").unwrap();
        assert!(store.load().unwrap().is_empty());
    }

    #[test]
    fn the_test_zone_shifts_like_eastern() {
        assert_eq!(
            TestZone
                .timestamp_opt(SPRING_FORWARD_UTC, 0)
                .unwrap()
                .to_rfc3339(),
            "2026-03-08T03:00:00-04:00"
        );
        assert_eq!(
            TestZone
                .timestamp_opt(SPRING_FORWARD_UTC - 1, 0)
                .unwrap()
                .to_rfc3339(),
            "2026-03-08T01:59:59-05:00"
        );
        assert_eq!(
            TestZone
                .timestamp_opt(FALL_BACK_UTC, 0)
                .unwrap()
                .to_rfc3339(),
            "2026-11-01T01:00:00-05:00"
        );
    }

    #[test]
    fn a_disabled_task_never_fires() {
        let mut every = task(Recurrence::Every { minutes: 10 });
        every.enabled = false;
        assert_eq!(next_after(&every, utc("2026-05-01T09:00:00Z")), None);
    }

    #[test]
    fn once_fires_only_in_the_future() {
        let once = task(Recurrence::Once {
            at: at("2026-06-01T12:00:00Z"),
        });
        assert_eq!(
            next_after(&once, utc("2026-06-01T11:59:59Z")),
            Some(at("2026-06-01T12:00:00Z"))
        );
        assert_eq!(next_after(&once, utc("2026-06-01T12:00:00Z")), None);
        assert_eq!(next_after(&once, utc("2026-06-02T00:00:00Z")), None);
    }

    #[test]
    fn grace_covers_a_late_start_only() {
        let due = at("2026-06-01T12:00:00Z");
        assert!(within_grace(due, at("2026-06-01T12:00:00Z")));
        assert!(within_grace(due, at("2026-06-01T12:02:00Z")));
        assert!(!within_grace(due, at("2026-06-01T12:02:01Z")));
        assert!(!within_grace(due, at("2026-06-01T11:59:59Z")));
    }

    #[test]
    fn every_waits_one_interval_after_creation() {
        let every = task(Recurrence::Every { minutes: 15 });
        assert_eq!(
            next_after(&every, utc("2026-05-01T08:00:00Z")),
            Some(at("2026-05-01T08:15:00Z"))
        );
        // Created in the future still waits a full interval.
        assert_eq!(
            next_after(&every, utc("2026-05-01T07:00:00Z")),
            Some(at("2026-05-01T08:15:00Z"))
        );
        // Exactly due is not "after": the next slot is a whole interval on.
        assert_eq!(
            next_after(&every, utc("2026-05-01T08:15:00Z")),
            Some(at("2026-05-01T08:30:00Z"))
        );
    }

    #[test]
    fn every_counts_from_the_last_run_and_skips_missed_slots() {
        let mut every = task(Recurrence::Every { minutes: 60 });
        every.last_run_at = Some(at("2026-05-01T10:00:00Z"));
        assert_eq!(
            next_after(&every, utc("2026-05-01T10:30:00Z")),
            Some(at("2026-05-01T11:00:00Z"))
        );
        // The app was closed for hours: one next slot, on the grid, not a backlog.
        assert_eq!(
            next_after(&every, utc("2026-05-01T14:20:30Z")),
            Some(at("2026-05-01T15:00:00Z"))
        );
        assert_eq!(
            next_after(&every, utc("2026-05-01T14:59:59.999Z")),
            Some(at("2026-05-01T15:00:00Z"))
        );
    }

    #[test]
    fn every_never_goes_below_the_floor() {
        for minutes in [0, 1, 4] {
            let every = task(Recurrence::Every { minutes });
            assert_eq!(
                next_after(&every, utc("2026-05-01T08:00:00Z")),
                Some(at("2026-05-01T08:05:00Z"))
            );
        }
        let five = task(Recurrence::Every { minutes: 5 });
        assert_eq!(
            next_after(&five, utc("2026-05-01T08:05:00Z")),
            Some(at("2026-05-01T08:10:00Z"))
        );
    }

    #[test]
    fn weekly_fires_today_before_its_time_and_later_after() {
        // 2026-05-04 is a Monday.
        let monday_nine = weekly(MON, 9, 0);
        assert_eq!(
            next_after(&monday_nine, utc("2026-05-04T08:59:59Z")),
            Some(at("2026-05-04T09:00:00Z"))
        );
        assert_eq!(
            next_after(&monday_nine, utc("2026-05-04T09:00:00Z")),
            Some(at("2026-05-11T09:00:00Z"))
        );
        assert_eq!(
            next_after(&monday_nine, utc("2026-05-04T17:00:00Z")),
            Some(at("2026-05-11T09:00:00Z"))
        );
    }

    #[test]
    fn weekly_picks_the_next_set_day_and_wraps_the_week() {
        let mon_wed = weekly(MON | WED, 9, 30);
        // Tuesday -> Wednesday.
        assert_eq!(
            next_after(&mon_wed, utc("2026-05-05T12:00:00Z")),
            Some(at("2026-05-06T09:30:00Z"))
        );
        // Friday -> next Monday.
        assert_eq!(
            next_after(&mon_wed, utc("2026-05-08T12:00:00Z")),
            Some(at("2026-05-11T09:30:00Z"))
        );
        // Sunday alone, asked on Sunday after the time: a week on.
        assert_eq!(
            next_after(&weekly(SUN, 6, 0), utc("2026-05-10T07:00:00Z")),
            Some(at("2026-05-17T06:00:00Z"))
        );
    }

    #[test]
    fn daily_fires_every_day() {
        let daily = weekly(ALL_DAYS, 7, 15);
        assert_eq!(
            next_after(&daily, utc("2026-05-04T07:14:00Z")),
            Some(at("2026-05-04T07:15:00Z"))
        );
        assert_eq!(
            next_after(&daily, utc("2026-05-04T07:15:00Z")),
            Some(at("2026-05-05T07:15:00Z"))
        );
        // Across a month and a year end.
        assert_eq!(
            next_after(&daily, utc("2026-12-31T08:00:00Z")),
            Some(at("2027-01-01T07:15:00Z"))
        );
    }

    #[test]
    fn weekly_uses_the_local_wall_clock() {
        // 09:00 in UTC-5 is 14:00Z in winter and 13:00Z once daylight time starts.
        let daily = weekly(ALL_DAYS, 9, 0);
        assert_eq!(
            next_after(&daily, zoned("2026-01-15T00:00:00Z")),
            Some(at("2026-01-15T14:00:00Z"))
        );
        assert_eq!(
            next_after(&daily, zoned("2026-07-15T00:00:00Z")),
            Some(at("2026-07-15T13:00:00Z"))
        );
        // The local date decides the day: Monday 22:00 local is already Tuesday in UTC.
        assert_eq!(
            next_after(&weekly(MON, 23, 0), zoned("2026-05-05T02:00:00Z")),
            Some(at("2026-05-05T03:00:00Z"))
        );
    }

    #[test]
    fn a_time_inside_the_spring_forward_gap_moves_an_hour_later() {
        // 2026-03-08 02:30 local does not exist (02:00 jumps to 03:00): it fires at 03:30 local,
        // 07:30Z. The next day it is 02:30 again.
        let daily = weekly(ALL_DAYS, 2, 30);
        assert_eq!(
            next_after(&daily, zoned("2026-03-08T00:00:00Z")),
            Some(at("2026-03-08T07:30:00Z"))
        );
        assert_eq!(
            next_after(&daily, zoned("2026-03-08T07:30:00Z")),
            Some(at("2026-03-09T06:30:00Z"))
        );
        // The day before is untouched: 02:30 EST = 07:30Z.
        assert_eq!(
            next_after(&daily, zoned("2026-03-07T00:00:00Z")),
            Some(at("2026-03-07T07:30:00Z"))
        );
    }

    #[test]
    fn a_time_in_the_repeated_autumn_hour_fires_at_its_first_pass() {
        // 2026-11-01 01:30 local happens at 05:30Z (daylight) and 06:30Z (standard).
        let daily = weekly(ALL_DAYS, 1, 30);
        assert_eq!(
            next_after(&daily, zoned("2026-11-01T00:00:00Z")),
            Some(at("2026-11-01T05:30:00Z"))
        );
        // Between the passes it does not fire a second time: the next is the following day.
        assert_eq!(
            next_after(&daily, zoned("2026-11-01T05:45:00Z")),
            Some(at("2026-11-02T06:30:00Z"))
        );
        assert_eq!(
            next_after(&daily, zoned("2026-11-01T06:30:00Z")),
            Some(at("2026-11-02T06:30:00Z"))
        );
    }

    #[test]
    fn the_host_zone_works_with_chrono_local() {
        // Only that the generic call compiles and answers for a real zone type.
        let now = chrono::Local::now();
        assert!(next_after(&weekly(ALL_DAYS, 3, 0), now).is_some());
    }
}
