//! The schedules dialog's state, actions and their handlers.

use super::*;

pub(super) const LIST_WIDTH: f32 = 280.0;

pub(super) const DETAIL_WIDTH: f32 = 600.0;

/// The dialog keeps one size whatever it shows.
pub(super) const BODY_HEIGHT: f32 = 520.0;

/// Where the user wanted to go while something was unsaved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Leave {
    Close,
    Select(ScheduleId),
    New,
    OpenSession(SessionId),
}

/// What a click asks for; applied once the dialog has drawn.
pub(super) enum Action {
    Go(Leave),
    Discard,
    KeepEditing,
    Save,
    Delete,
    RunNow,
}

pub struct SchedulesModal {
    /// The saved task shown; `None` while a new one is being composed.
    pub(super) selected: Option<ScheduleId>,
    /// The id a new task is saved under.
    pub(super) new_id: ScheduleId,
    pub(super) form: Form,
    /// The form as last loaded or saved: what `form` is compared to.
    pub(super) baseline: Form,
    /// A save the runtime has not answered yet, with the form it was made from.
    pub(super) saving: Option<(ScheduleId, Form)>,
    pub(super) leaving: Option<Leave>,
}

impl SchedulesModal {
    pub(super) fn with(selected: Option<ScheduleId>, form: Form) -> Self {
        Self {
            selected,
            new_id: ScheduleId::new(),
            baseline: form.clone(),
            form,
            saving: None,
            leaving: None,
        }
    }

    pub(super) fn dirty(&self) -> bool {
        self.form != self.baseline
    }

    pub(super) fn saved<'a>(&self, tasks: &'a [ScheduledTask]) -> Option<&'a ScheduledTask> {
        let id = self.selected?;
        tasks.iter().find(|t| t.id == id)
    }

    fn load(&mut self, task: &ScheduledTask, now: DateTime<Local>) {
        *self = Self::with(Some(task.id), Form::from_task(task, now));
    }

    fn load_new(&mut self, form: Form) {
        *self = Self::with(None, form);
    }

    /// Follows the runtime's list: a save arrived, or something changed elsewhere.
    pub(crate) fn on_updated(&mut self, tasks: &[ScheduledTask], now: DateTime<Local>) {
        if let Some((id, submitted)) = self.saving.take() {
            if let Some(task) = tasks.iter().find(|t| t.id == id) {
                let saved = Form::from_task(task, now);
                // What was typed while the save was on its way stays.
                if self.form == submitted {
                    self.form = saved.clone();
                }
                self.baseline = saved;
                self.selected = Some(id);
                return;
            }
            self.saving = Some((id, submitted));
        }
        let Some(id) = self.selected else {
            return;
        };
        match tasks.iter().find(|t| t.id == id) {
            Some(task) => {
                let fresh = Form::from_task(task, now);
                if !self.dirty() {
                    self.form = fresh.clone();
                }
                self.baseline = fresh;
            }
            // Deleted elsewhere: what is typed stays, as a task not saved yet.
            None if self.dirty() => {
                self.selected = None;
                self.new_id = ScheduleId::new();
            }
            None => match tasks.first() {
                Some(first) => self.load(first, now),
                None => {
                    self.selected = None;
                    self.new_id = ScheduleId::new();
                }
            },
        }
    }

    pub fn on_error(&mut self) {
        self.saving = None;
    }
}

impl App {
    /// The form of a new task: the first open workspace, the first agent's default model.
    fn blank_schedule_form(&self, now: DateTime<Local>) -> Form {
        let workspace = self
            .home
            .workspaces
            .iter()
            .find(|w| w.is_open)
            .or_else(|| self.home.workspaces.first())
            .map(|w| w.root_path.clone())
            .unwrap_or_default();
        let provider = self
            .selectable_providers()
            .first()
            .copied()
            .unwrap_or(ProviderId::Claude);
        let spec = modal::default_spec(self, provider);
        Form::blank(now, workspace, provider, spec.model_id)
    }

    /// Opens the Schedules dialog on the first task, or on a new one when there are none.
    pub fn open_schedules_modal(&mut self) {
        if self.schedules_modal.is_some() {
            return;
        }
        let now = Local::now();
        self.schedules_modal = Some(match self.schedules.first() {
            Some(task) => SchedulesModal::with(Some(task.id), Form::from_task(task, now)),
            None => SchedulesModal::with(None, self.blank_schedule_form(now)),
        });
    }

    /// The runtime's list of tasks changed.
    pub(crate) fn on_schedules_updated(&mut self, tasks: Vec<ScheduledTask>) {
        if let Some(modal) = self.schedules_modal.as_mut() {
            modal.on_updated(&tasks, Local::now());
        }
        self.schedules = tasks;
    }

    /// The save shortcut, while the dialog is open.
    pub(crate) fn save_in_schedules_modal(&mut self) {
        let Some(mut modal) = self.schedules_modal.take() else {
            return;
        };
        if modal.dirty() {
            self.apply_schedule_action(&mut modal, Action::Save);
        }
        self.schedules_modal = Some(modal);
    }

    /// Carries out a click; returns false when the dialog should close.
    pub(super) fn apply_schedule_action(
        &mut self,
        modal: &mut SchedulesModal,
        action: Action,
    ) -> bool {
        match action {
            Action::Go(to) => {
                if modal.dirty() {
                    modal.leaving = Some(to);
                } else {
                    return self.leave_schedule(modal, to);
                }
            }
            Action::Discard => {
                if let Some(to) = modal.leaving.take() {
                    modal.form = modal.baseline.clone();
                    return self.leave_schedule(modal, to);
                }
            }
            Action::KeepEditing => modal.leaving = None,
            Action::Save => self.save_schedule_form(modal),
            Action::Delete => {
                if let Some(id) = modal.selected {
                    let _ = self.cmd_tx.send(ManagerCmd::DeleteSchedule(id));
                    // The next task, else a new one, takes the place at once.
                    let now = Local::now();
                    match self.schedules.iter().find(|t| t.id != id) {
                        Some(next) => modal.load(next, now),
                        None => modal.load_new(self.blank_schedule_form(now)),
                    }
                }
            }
            Action::RunNow => {
                if let Some(id) = modal.selected.filter(|_| !modal.dirty()) {
                    let _ = self.cmd_tx.send(ManagerCmd::RunScheduleNow(id));
                }
            }
        }
        true
    }

    /// Goes where a click asked, once nothing is unsaved; returns false when the dialog closes.
    fn leave_schedule(&mut self, modal: &mut SchedulesModal, to: Leave) -> bool {
        let now = Local::now();
        match to {
            Leave::Close => return false,
            Leave::Select(id) => {
                if let Some(task) = self.schedules.iter().find(|t| t.id == id) {
                    modal.load(task, now);
                }
            }
            Leave::New => modal.load_new(self.blank_schedule_form(now)),
            Leave::OpenSession(id) => {
                self.open_session(id);
                return false;
            }
        }
        true
    }

    fn save_schedule_form(&mut self, modal: &mut SchedulesModal) {
        if modal.saving.is_some() {
            return;
        }
        let id = modal.selected.unwrap_or(modal.new_id);
        let base = self.schedules.iter().find(|t| t.id == id);
        let now = OffsetDateTime::now_utc();
        if let Ok(task) = modal.form.to_task(base, id, now) {
            let _ = self.cmd_tx.send(ManagerCmd::SaveSchedule(task));
            modal.saving = Some((id, modal.form.clone()));
        }
    }
}
