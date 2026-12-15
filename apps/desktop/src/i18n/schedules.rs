//! The words of scheduled tasks: the menu entry, the status badges and the editor, with their
//! English.

/// One field per text: `&'static str` when fixed, `fn` when built from values.
pub struct Strings {
    /// App menu entry that opens the schedules dialog.
    pub menu_item: &'static str,
    /// Schedules dialog title.
    pub title: &'static str,
    /// Badge of a run in progress.
    pub status_running: &'static str,
    /// Badge of a run that finished its task.
    pub status_success: &'static str,
    /// Badge of a run that could not go on without a person.
    pub status_blocked: &'static str,
    /// Badge of a run that failed.
    pub status_failed: &'static str,
    /// Badge of a run skipped because the previous one was still going.
    pub status_skipped: &'static str,
    /// Badge of a run that came due while the app or computer was off.
    pub status_missed: &'static str,
    /// Label of the task title field.
    pub field_title: &'static str,
    /// Label of the switch that turns a task on or off.
    pub field_enabled: &'static str,
    /// Label of the workspace picker.
    pub field_workspace: &'static str,
    /// Label of the provider and model picker.
    pub field_agent: &'static str,
    /// Label of the effort picker.
    pub field_effort: &'static str,
    /// Label of the switch that lets the run act without asking.
    pub field_auto: &'static str,
    /// Label of the recurrence section; times are the computer's local time.
    pub field_schedule: &'static str,
    /// Recurrence: one time.
    pub kind_once: &'static str,
    /// Recurrence: every so many minutes or hours.
    pub kind_every: &'static str,
    /// Recurrence: every day at a time.
    pub kind_daily: &'static str,
    /// Recurrence: chosen weekdays at a time.
    pub kind_weekly: &'static str,
    /// Label of the prompt field.
    pub field_prompt: &'static str,
    /// Button that deletes the task.
    pub delete: &'static str,
    /// Button that starts the task now.
    pub run_now: &'static str,
    /// Button that saves the task.
    pub save: &'static str,
    /// Heading and button of a task not yet saved.
    pub new_schedule: &'static str,
    /// Warning beside the leave buttons.
    pub unsaved: &'static str,
    /// Button that drops unsaved edits.
    pub discard: &'static str,
    /// Button that stays on the unsaved task.
    pub keep_editing: &'static str,
    /// Button that opens the session of the last run.
    pub open_session: &'static str,
    /// Label of the time of the last run.
    pub last_run: &'static str,
    /// Label of the time of the next run.
    pub next_run: &'static str,
    /// Note that tasks only run while the app is open and the computer is on.
    pub pc_on_note: &'static str,
    /// List of tasks when there are none.
    pub none_yet: &'static str,
    /// Heading of a task not yet saved.
    pub new_unsaved: &'static str,
    /// Next-run text of a task that is turned off.
    pub paused: &'static str,
    /// Cadence of a one-time task at the given date and time.
    pub cadence_once: fn(&str) -> String,
    /// Cadence of a task that repeats every so many minutes.
    pub cadence_every: fn(u32) -> String,
    /// Cadence of a daily task at the given time.
    pub cadence_daily: fn(&str) -> String,
    /// Cadence of a task on weekdays only (Monday to Friday) at the given time.
    pub cadence_weekdays: fn(&str) -> String,
    /// Cadence of a task on the given days at the given time.
    pub cadence_days: fn(&str, &str) -> String,
    /// Short day names, Monday first.
    pub day_names: [&'static str; 7],
    /// Label of the date field of a one-time task.
    pub field_date: &'static str,
    /// Label of the time-of-day field.
    pub field_time: &'static str,
    /// Label of the minutes field of a repeating task.
    pub field_minutes: &'static str,
    /// Unit after the minutes field.
    pub minutes_unit: &'static str,
    /// Text of the next run, given its date and time.
    pub next_run_at: fn(&str) -> String,
    /// Shown when the workspace of a task is not in the list.
    pub workspace_missing: &'static str,
    /// Shown when no workspace is picked.
    pub workspace_pick: &'static str,
    /// Problem: the date is not a valid `YYYY-MM-DD`.
    pub bad_date: &'static str,
    /// Problem: the time is not a valid `HH:MM`.
    pub bad_time: &'static str,
    /// Problem: the minutes are not a number.
    pub bad_minutes: &'static str,
    /// Problem: the task has no workspace.
    pub no_workspace: &'static str,
    /// Note under the prompt: nobody answers questions.
    pub unattended_note: &'static str,
    /// Note under the prompt when Auto is off.
    pub auto_off_note: &'static str,
    /// Last run line of a task that never ran.
    pub never_run: &'static str,
    /// Hint of the title field.
    pub title_hint: &'static str,
    /// Hint of the prompt field.
    pub prompt_hint: &'static str,
}

pub const EN: Strings = Strings {
    menu_item: "Schedules\u{2026}",
    title: "Schedules",
    status_running: "Running",
    status_success: "Success",
    status_blocked: "Blocked",
    status_failed: "Failed",
    status_skipped: "Skipped",
    status_missed: "Missed (PC off)",
    field_title: "Title",
    field_enabled: "Enabled",
    field_workspace: "Workspace",
    field_agent: "Agent",
    field_effort: "Effort",
    field_auto: "Auto",
    field_schedule: "Schedule (local time)",
    kind_once: "Once",
    kind_every: "Every",
    kind_daily: "Daily",
    kind_weekly: "Weekly",
    field_prompt: "Prompt",
    delete: "Delete",
    run_now: "Run now",
    save: "Save",
    new_schedule: "New schedule",
    unsaved: "Unsaved changes",
    discard: "Discard",
    keep_editing: "Keep editing",
    open_session: "Open session",
    last_run: "Last run",
    next_run: "Next run",
    pc_on_note: "Schedules run only while Xade is open and your PC is turned on.",
    none_yet: "No schedules yet.",
    new_unsaved: "New schedule (unsaved)",
    paused: "Paused",
    cadence_once: |when| format!("Once \u{b7} {when}"),
    cadence_every: |minutes| format!("Every {minutes} min"),
    cadence_daily: |time| format!("Daily \u{b7} {time}"),
    cadence_weekdays: |time| format!("Mon\u{2013}Fri \u{b7} {time}"),
    cadence_days: |days, time| format!("{days} \u{b7} {time}"),
    day_names: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
    field_date: "Date (YYYY-MM-DD)",
    field_time: "At (HH:MM)",
    field_minutes: "Every",
    minutes_unit: "minutes",
    next_run_at: |when| format!("Next run: {when}"),
    workspace_missing: "(workspace not found)",
    workspace_pick: "Pick a workspace",
    bad_date: "Use a date like 2030-01-31",
    bad_time: "Use a time like 09:30",
    bad_minutes: "Minutes must be a number",
    no_workspace: "A task needs a workspace",
    unattended_note: "Runs unattended: the agent cannot ask you questions.",
    auto_off_note: "With Auto off, a run that needs approval waits until you open it.",
    never_run: "Never run",
    title_hint: "Task title",
    prompt_hint: "What should the agent do each time?",
};
