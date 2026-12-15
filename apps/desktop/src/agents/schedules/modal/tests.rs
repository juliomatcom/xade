//! Unit tests of `modal`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use super::*;
use xade_core::schedule::{Recurrence, ScheduleValidationError, ALL_DAYS};
use xade_core::Effort;

fn now() -> DateTime<Local> {
    Local::now()
}

fn blank() -> Form {
    Form::blank(now(), "/work".into(), ProviderId::Claude, "m".into())
}

fn filled() -> Form {
    let mut form = blank();
    form.title = "Digest".into();
    form.prompt = "Summarize the day".into();
    form
}

fn task(form: &Form) -> ScheduledTask {
    form.to_task(None, ScheduleId::new(), OffsetDateTime::now_utc())
        .unwrap()
}

#[test]
fn a_new_task_starts_on_with_auto_and_an_hour_ahead() {
    let form = blank();
    assert!(form.enabled && form.auto);
    assert_eq!(form.kind, Kind::Once);
    let saved = task(&filled());
    let Recurrence::Once { at } = saved.recurrence else {
        panic!("a one-time task");
    };
    assert!(at > OffsetDateTime::now_utc());
    assert!(at - OffsetDateTime::now_utc() <= time::Duration::minutes(61));
}

#[test]
fn every_kind_comes_back_from_the_task_it_made() {
    for kind in [Kind::Once, Kind::Every, Kind::Daily, Kind::Weekly] {
        let mut form = filled();
        form.kind = kind;
        form.minutes = "15".into();
        form.time = "07:05".into();
        form.date = "2099-01-01".into();
        form.days = 0b0000_0101;
        let saved = task(&form);
        match (kind, &saved.recurrence) {
            (Kind::Every, Recurrence::Every { minutes: 15 }) => {}
            (Kind::Daily, Recurrence::Weekly { days, .. }) => assert_eq!(*days, ALL_DAYS),
            (
                Kind::Weekly,
                Recurrence::Weekly {
                    days: 0b101,
                    hour: 7,
                    minute: 5,
                },
            ) => {}
            (Kind::Once, Recurrence::Once { .. }) => {}
            other => panic!("{other:?}"),
        }
        let back = Form::from_task(&saved, now());
        assert_eq!(back.kind, kind);
        if kind != Kind::Every {
            assert_eq!(back.time, form.time);
        }
    }
}

#[test]
fn a_form_that_is_not_a_task_says_why() {
    let problem = |edit: fn(&mut Form)| {
        let mut form = filled();
        edit(&mut form);
        form.to_task(None, ScheduleId::new(), OffsetDateTime::now_utc())
            .unwrap_err()
    };
    assert_eq!(
        problem(|f| f.title = " ".into()),
        Problem::Task(ScheduleValidationError::EmptyTitle)
    );
    assert_eq!(
        problem(|f| f.prompt.clear()),
        Problem::Task(ScheduleValidationError::EmptyPrompt)
    );
    assert_eq!(problem(|f| f.date = "tomorrow".into()), Problem::Date);
    assert_eq!(problem(|f| f.time = "25:00".into()), Problem::Time);
    assert_eq!(
        problem(|f| f.workspace = PathBuf::new()),
        Problem::Workspace
    );
    assert_eq!(
        problem(|f| f.date = "2001-01-01".into()),
        Problem::Task(ScheduleValidationError::InPast)
    );
    assert_eq!(
        problem(|f| {
            f.kind = Kind::Every;
            f.minutes = "4".into();
        }),
        Problem::Task(ScheduleValidationError::IntervalTooShort)
    );
    assert_eq!(
        problem(|f| {
            f.kind = Kind::Every;
            f.minutes = "often".into();
        }),
        Problem::Minutes
    );
    assert_eq!(
        problem(|f| {
            f.kind = Kind::Weekly;
            f.days = 0;
        }),
        Problem::Task(ScheduleValidationError::NoDays)
    );
}

#[test]
fn a_paused_task_may_keep_a_time_that_has_passed() {
    let mut form = filled();
    form.date = "2001-01-01".into();
    form.enabled = false;
    assert!(form
        .to_task(None, ScheduleId::new(), OffsetDateTime::now_utc())
        .is_ok());
}

#[test]
fn the_run_record_is_the_saved_tasks_not_the_forms() {
    let mut saved = task(&filled());
    saved.last_outcome = Some(ScheduleStatus::Success);
    saved.last_run_at = Some(OffsetDateTime::now_utc());
    let mut form = Form::from_task(&saved, now());
    form.title = "Renamed".into();
    let edited = form
        .to_task(Some(&saved), saved.id, OffsetDateTime::now_utc())
        .unwrap();
    assert_eq!(edited.title, "Renamed");
    assert_eq!(edited.created_at, saved.created_at);
    assert_eq!(edited.last_outcome, Some(ScheduleStatus::Success));
    assert_eq!(edited.last_run_at, saved.last_run_at);
}

#[test]
fn the_cadence_reads_as_the_list_shows_it() {
    let mut form = filled();
    form.date = "2099-01-01".into();
    form.kind = Kind::Every;
    form.minutes = "30".into();
    assert_eq!(form::cadence(&task(&form)), "Every 30 min");
    form.kind = Kind::Daily;
    form.time = "09:00".into();
    assert_eq!(form::cadence(&task(&form)), "Daily \u{b7} 09:00");
    form.kind = Kind::Weekly;
    form.days = 0b001_1111;
    assert_eq!(form::cadence(&task(&form)), "Mon\u{2013}Fri \u{b7} 09:00");
    form.days = 0b100_0001;
    assert_eq!(form::cadence(&task(&form)), "Mon, Sun \u{b7} 09:00");
    form.kind = Kind::Once;
    assert!(form::cadence(&task(&form)).starts_with("Once \u{b7} 20"));
}

#[test]
fn editing_makes_it_dirty_and_a_save_makes_it_clean() {
    let mut modal = SchedulesModal::with(None, filled());
    assert!(!modal.dirty());
    modal.form.title = "Digest 2".into();
    assert!(modal.dirty());

    let id = modal.new_id;
    let sent = modal
        .form
        .to_task(None, id, OffsetDateTime::now_utc())
        .unwrap();
    modal.saving = Some((id, modal.form.clone()));
    // Typed while the save was on its way.
    modal.form.prompt.push_str(" and the week");
    modal.on_updated(std::slice::from_ref(&sent), now());
    assert_eq!(modal.selected, Some(id));
    assert!(modal.dirty());
    assert_eq!(modal.baseline.title, "Digest 2");

    modal.form = modal.baseline.clone();
    modal.saving = Some((id, modal.form.clone()));
    modal.on_updated(std::slice::from_ref(&sent), now());
    assert!(!modal.dirty());
}

#[test]
fn a_task_changed_elsewhere_reaches_a_clean_editor_and_spares_an_edited_one() {
    let saved = task(&filled());
    let mut changed = saved.clone();
    changed.title = "Elsewhere".into();
    for edited in [false, true] {
        let mut modal = SchedulesModal::with(Some(saved.id), Form::from_task(&saved, now()));
        if edited {
            modal.form.prompt = "mine".into();
        }
        modal.on_updated(std::slice::from_ref(&changed), now());
        assert_eq!(modal.form.title == "Elsewhere", !edited);
        assert_eq!(modal.form.prompt == "mine", edited);
    }
}

#[test]
fn a_task_deleted_elsewhere_moves_a_clean_editor_on_and_keeps_an_edited_one() {
    let gone = task(&filled());
    let other = task(&{
        let mut f = filled();
        f.title = "Other".into();
        f
    });
    let mut clean = SchedulesModal::with(Some(gone.id), Form::from_task(&gone, now()));
    clean.on_updated(std::slice::from_ref(&other), now());
    assert_eq!(clean.selected, Some(other.id));

    let mut edited = SchedulesModal::with(Some(gone.id), Form::from_task(&gone, now()));
    edited.form.title = "Mine".into();
    edited.on_updated(std::slice::from_ref(&other), now());
    assert!(edited.selected.is_none() && edited.dirty());
    assert_eq!(edited.form.title, "Mine");
}

#[test]
fn the_effort_of_a_task_is_kept() {
    let mut form = filled();
    form.effort = Effort::High;
    form.auto = false;
    let saved = task(&form);
    let back = Form::from_task(&saved, now());
    assert_eq!(back.effort, Effort::High);
    assert!(!back.auto);
}
