//! The teams dialog's state, actions and their handlers.

use super::*;

pub(super) const LIST_WIDTH: f32 = 240.0;

pub(super) const DETAIL_WIDTH: f32 = 640.0;

/// The dialog keeps one size whatever it shows.
pub(super) const BODY_HEIGHT: f32 = 460.0;

pub(super) const MODEL_WIDTH: f32 = 190.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Members,
    Instructions,
    Memory,
}

/// A team markdown file as edited, beside what the file held when last read or written.
pub(super) struct MarkdownDoc {
    pub(super) text: String,
    pub(super) saved: String,
    pub(super) hash: u64,
    /// The text of a save the runtime has not answered yet.
    pub(super) saving: Option<String>,
    /// The file changed since it was read: the user picks which version stays.
    pub(super) conflict: bool,
}

impl MarkdownDoc {
    pub(super) fn from_loaded(text: String, hash: u64) -> Self {
        Self {
            saved: text.clone(),
            text,
            hash,
            saving: None,
            conflict: false,
        }
    }

    pub(super) fn dirty(&self) -> bool {
        self.text != self.saved
    }

    pub(super) fn on_saved(&mut self, hash: u64) {
        if let Some(saved) = self.saving.take() {
            self.saved = saved;
            self.hash = hash;
            self.conflict = false;
        }
    }

    pub(super) fn on_conflict(&mut self) {
        self.saving = None;
        self.conflict = true;
    }
}

/// A team file "Open in editor" opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Doc {
    Instructions,
    Memory,
}

/// Where the user wanted to go while something was unsaved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Leave {
    Close,
    Select(TeamId),
    New,
    /// The dialogs make way for the editor showing the selected team's file.
    Editor(Doc),
}

/// What a click asks for; applied once the dialog has drawn.
pub(super) enum Action {
    Go(Leave),
    Discard,
    KeepEditing,
    Rename,
    Copy,
    Delete,
    SaveMembers,
    SaveInstructions { overwrite: bool },
    SaveMemory { overwrite: bool },
    Reload,
}

#[derive(Default)]
pub struct TeamsModal {
    /// The saved team shown; `None` while a new one is being composed.
    pub(super) selected: Option<TeamId>,
    /// The roster as edited; a new team lives only here until saved.
    pub(super) form: Option<SavedTeam>,
    /// The selected team's name as edited in the list.
    pub(super) name: String,
    pub(super) tab: Option<Tab>,
    pub(super) instructions: Option<MarkdownDoc>,
    pub(super) memory: Option<MarkdownDoc>,
    /// Set when `ReadTeamDetail` fails so the tabs show a Retry instead of spinning forever.
    pub(super) detail_error: Option<String>,
    pub(super) leaving: Option<Leave>,
    /// Copy was clicked: the copy gets selected when it arrives.
    pub(super) awaiting_copy: bool,
}

impl TeamsModal {
    pub(super) fn tab(&self) -> Tab {
        self.tab.unwrap_or(Tab::Members)
    }

    pub(super) fn saved<'a>(&self, teams: &'a [SavedTeam]) -> Option<&'a SavedTeam> {
        let id = self.selected?;
        teams.iter().find(|t| t.id == id)
    }

    /// Whether the roster differs from the saved one; a new team always does.
    pub(super) fn members_dirty(&self, teams: &[SavedTeam]) -> bool {
        match (&self.form, self.saved(teams)) {
            (Some(form), Some(saved)) => form.members != saved.members,
            (Some(_), None) => self.selected.is_none(),
            (None, _) => false,
        }
    }

    pub(super) fn dirty(&self, teams: &[SavedTeam]) -> bool {
        let instructions = self.instructions.as_ref().is_some_and(MarkdownDoc::dirty);
        let memory = self.memory.as_ref().is_some_and(MarkdownDoc::dirty);
        instructions || memory || self.members_dirty(teams)
    }

    pub(super) fn clear_detail(&mut self) {
        self.instructions = None;
        self.memory = None;
        self.detail_error = None;
    }

    /// Shows a saved team and asks for its files.
    pub(super) fn select(&mut self, team: &SavedTeam, cmd: &impl Fn(ManagerCmd)) {
        self.selected = Some(team.id);
        self.name.clone_from(&team.name);
        self.form = Some(team.clone());
        self.clear_detail();
        cmd(ManagerCmd::ReadTeamDetail(team.id));
    }

    // ----- reports from the runtime -------------------------------------------------------

    pub fn on_detail(
        &mut self,
        team_id: TeamId,
        instructions: String,
        instructions_hash: u64,
        memory: String,
        memory_hash: u64,
    ) {
        if self.selected != Some(team_id) {
            return;
        }
        self.detail_error = None;
        // Unsaved typing is never replaced.
        if self.instructions.as_ref().is_none_or(|d| !d.dirty()) {
            self.instructions = Some(MarkdownDoc::from_loaded(instructions, instructions_hash));
        }
        if self.memory.as_ref().is_none_or(|d| !d.dirty()) {
            self.memory = Some(MarkdownDoc::from_loaded(memory, memory_hash));
        }
    }

    pub fn on_instructions_saved(&mut self, team_id: TeamId, hash: u64) {
        if let Some(doc) = self
            .instructions
            .as_mut()
            .filter(|_| self.selected == Some(team_id))
        {
            doc.on_saved(hash);
        }
    }

    pub fn on_instructions_conflict(&mut self, team_id: TeamId) {
        if let Some(doc) = self
            .instructions
            .as_mut()
            .filter(|_| self.selected == Some(team_id))
        {
            doc.on_conflict();
        }
    }

    pub fn on_memory_saved(&mut self, team_id: TeamId, hash: u64) {
        if let Some(doc) = self
            .memory
            .as_mut()
            .filter(|_| self.selected == Some(team_id))
        {
            doc.on_saved(hash);
        }
    }

    pub fn on_memory_conflict(&mut self, team_id: TeamId) {
        if let Some(doc) = self
            .memory
            .as_mut()
            .filter(|_| self.selected == Some(team_id))
        {
            doc.on_conflict();
        }
    }

    /// `before` is what the app held for the team until now.
    pub fn on_team_saved(
        &mut self,
        before: Option<&SavedTeam>,
        saved: &SavedTeam,
        cmd: &impl Fn(ManagerCmd),
    ) {
        let Some(form) = self.form.as_mut().filter(|f| f.id == saved.id) else {
            return;
        };
        if self.selected.is_none() {
            // The new team now exists.
            self.select(saved, cmd);
            return;
        }
        // An untouched roster or name follows what was saved elsewhere.
        if before.is_none_or(|b| b.members == form.members) {
            form.members.clone_from(&saved.members);
        }
        if before.is_none_or(|b| b.name == self.name) {
            self.name.clone_from(&saved.name);
        }
        form.name.clone_from(&saved.name);
    }

    pub fn on_team_copied(&mut self, copy: &SavedTeam, cmd: &impl Fn(ManagerCmd)) {
        if std::mem::take(&mut self.awaiting_copy) {
            self.select(copy, cmd);
        }
    }

    /// `rest` is the list without the deleted team.
    pub fn on_team_deleted(&mut self, id: TeamId, rest: &[SavedTeam], cmd: &impl Fn(ManagerCmd)) {
        if self.selected != Some(id) {
            return;
        }
        self.selected = None;
        self.form = None;
        self.leaving = None;
        self.clear_detail();
        if let Some(next) = rest.first() {
            self.select(next, cmd);
        }
    }

    pub fn is_selected(&self, team_id: TeamId) -> bool {
        self.selected == Some(team_id)
    }

    pub fn on_detail_failed(&mut self, team_id: TeamId, message: String) {
        if self.selected == Some(team_id) {
            self.detail_error = Some(message);
        }
    }

    pub fn on_error(&mut self) {
        if let Some(i) = self.instructions.as_mut() {
            i.saving = None;
        }
        if let Some(m) = self.memory.as_mut() {
            m.saving = None;
        }
        self.awaiting_copy = false;
    }
}

impl App {
    /// Opens the Teams dialog on `team` (else the first one), at `tab`.
    pub fn open_teams(&mut self, team: Option<TeamId>, tab: Tab) {
        // Another Xade Code window may have saved teams since the list was read.
        self.list_teams();
        let mut modal = match self.teams_modal.take() {
            // Already open: what is typed there stays.
            Some(modal) if modal.dirty(&self.saved_teams) => modal,
            _ => TeamsModal::default(),
        };
        modal.tab = Some(tab);
        // Else the team last shown, else the first.
        let wanted = team
            .or(self.last_team)
            .and_then(|id| self.saved_team(id))
            .or_else(|| self.saved_teams.first());
        match wanted {
            Some(team) if modal.dirty(&self.saved_teams) => {
                if modal.selected != Some(team.id) {
                    modal.leaving = Some(Leave::Select(team.id));
                }
            }
            Some(team) => {
                let cmd = |c| {
                    let _ = self.cmd_tx.send(c);
                };
                modal.select(team, &cmd);
            }
            None => {}
        }
        self.teams_modal = Some(modal);
    }

    /// The save shortcut, while the dialog is open.
    pub(crate) fn save_in_teams_modal(&mut self) {
        let Some(mut modal) = self.teams_modal.take() else {
            return;
        };
        match modal.tab() {
            Tab::Members if modal.members_dirty(&self.saved_teams) => {
                self.apply_team_action(&mut modal, Action::SaveMembers);
            }
            Tab::Instructions => {
                let save = Action::SaveInstructions { overwrite: false };
                self.apply_team_action(&mut modal, save);
            }
            Tab::Memory => {
                let save = Action::SaveMemory { overwrite: false };
                self.apply_team_action(&mut modal, save);
            }
            Tab::Members => {}
        }
        self.teams_modal = Some(modal);
    }

    /// Carries out a click; returns false when the dialog should close.
    pub(super) fn apply_team_action(&mut self, modal: &mut TeamsModal, action: Action) -> bool {
        let send = |c| {
            let _ = self.cmd_tx.send(c);
        };
        let team = modal.saved(&self.saved_teams);
        match action {
            Action::Go(to) => {
                if modal.dirty(&self.saved_teams) {
                    modal.leaving = Some(to);
                } else {
                    return self.leave_team(modal, to);
                }
            }
            Action::Discard => {
                if let Some(to) = modal.leaving.take() {
                    return self.leave_team(modal, to);
                }
            }
            Action::KeepEditing => modal.leaving = None,
            Action::Rename => {
                let name = modal.name.trim();
                match team {
                    Some(team) if !name.is_empty() && name != team.name => {
                        send(ManagerCmd::SaveTeam(SavedTeam {
                            name: name.to_string(),
                            ..team.clone()
                        }));
                    }
                    Some(team) => modal.name.clone_from(&team.name),
                    None => {}
                }
            }
            Action::Copy => {
                if let Some(team) = team {
                    modal.awaiting_copy = true;
                    send(ManagerCmd::CopyTeam {
                        source_id: team.id,
                        members_override: None,
                    });
                }
            }
            Action::Delete => {
                if let Some(team) = team {
                    self.pending_delete = Some(PendingDelete {
                        target: PendingDeleteTarget::Team(team.id),
                        title: team.name.clone(),
                        provider: xade_core::ProviderId::Claude,
                    });
                }
            }
            Action::SaveMembers => {
                if let Some(form) = &modal.form {
                    if xade_core::validate_team(form).is_ok() {
                        send(ManagerCmd::SaveTeam(form.clone()));
                    }
                }
            }
            Action::SaveInstructions { overwrite } => {
                if let (Some(team_id), Some(doc)) = (modal.selected, modal.instructions.as_mut()) {
                    let changed = doc.dirty() || overwrite;
                    // A conflict waits for the user to choose.
                    if changed && doc.saving.is_none() && (overwrite || !doc.conflict) {
                        doc.saving = Some(doc.text.clone());
                        send(ManagerCmd::WriteTeamInstructions {
                            team_id,
                            text: doc.text.clone(),
                            expected_hash: (!overwrite).then_some(doc.hash),
                        });
                    }
                }
            }
            Action::SaveMemory { overwrite } => {
                if let (Some(team_id), Some(doc)) = (modal.selected, modal.memory.as_mut()) {
                    let changed = doc.dirty() || overwrite;
                    if changed && doc.saving.is_none() && (overwrite || !doc.conflict) {
                        doc.saving = Some(doc.text.clone());
                        send(ManagerCmd::WriteTeamMemory {
                            team_id,
                            text: doc.text.clone(),
                            expected_hash: (!overwrite).then_some(doc.hash),
                        });
                    }
                }
            }
            Action::Reload => {
                if let Some(id) = modal.selected {
                    modal.instructions = None;
                    modal.memory = None;
                    modal.detail_error = None;
                    send(ManagerCmd::ReadTeamDetail(id));
                }
            }
        }
        true
    }

    pub(super) fn leave_team(&mut self, modal: &mut TeamsModal, to: Leave) -> bool {
        match to {
            Leave::Close => return false,
            Leave::Editor(doc) => {
                let Some(team) = modal.saved(&self.saved_teams) else {
                    return true;
                };
                match doc {
                    Doc::Instructions => self.open_team_instructions(team.id),
                    Doc::Memory => self.open_memory(MemoryScope::Team, Some(team_place(team))),
                }
                // A New Multi-Session dialog under this one comes back as it was left.
                if let Some(draft) = self.multi_create.take() {
                    self.multi_create_parked = Some(draft);
                }
                return false;
            }
            Leave::Select(id) => {
                if let Some(team) = self.saved_teams.iter().find(|t| t.id == id) {
                    let cmd = |c| {
                        let _ = self.cmd_tx.send(c);
                    };
                    modal.select(team, &cmd);
                }
            }
            Leave::New => {
                let providers = self.selectable_providers();
                let Some(&first) = providers.first() else {
                    self.warn(crate::i18n::t().agents.teams_no_provider);
                    return true;
                };
                let second = providers.get(1).copied().unwrap_or(first);
                let members = [first, second]
                    .map(|p| SavedTeamMember {
                        provider_id: p,
                        model_id: modal::default_spec(self, p).model_id,
                        effort: Effort::Default,
                        name: String::new(),
                    })
                    .to_vec();
                modal.selected = None;
                modal.clear_detail();
                modal.name.clear();
                modal.tab = Some(Tab::Members);
                modal.form = Some(SavedTeam {
                    id: TeamId::new(),
                    name: String::new(),
                    members,
                });
            }
        }
        true
    }
}
