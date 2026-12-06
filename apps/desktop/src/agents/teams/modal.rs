//! The Teams dialog: the saved teams on the left, and the picked one's members, instructions
//! and memory on the right. Everything it shows comes from the runtime's reports; it reads and
//! writes no file itself.

use std::path::PathBuf;

use egui::RichText;
use xade_core::memory::MAX_SCOPE_BYTES;
use xade_core::{
    assign_handles, Effort, MemoryScope, SavedTeam, SavedTeamMember, TeamId, WorkspaceId,
};
use xade_runtime::{ManagerCmd, TeamRef};

use crate::agents::memory::Place;
use crate::agents::teams;
use crate::app::App;
use crate::icons;
use crate::settings::theme;
use crate::widgets::delete_modal::{PendingDelete, PendingDeleteTarget};
use crate::widgets::loading;
use crate::windows::header;
use crate::windows::multi_modal::{self, Columns, MemberFields};

const LIST_WIDTH: f32 = 240.0;
const DETAIL_WIDTH: f32 = 640.0;
/// The dialog keeps one size whatever it shows.
const BODY_HEIGHT: f32 = 460.0;
const MODEL_WIDTH: f32 = 190.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Members,
    Instructions,
    Memory,
}

/// A team markdown file as edited, beside what the file held when last read or written.
struct MarkdownDoc {
    text: String,
    saved: String,
    hash: u64,
    /// The text of a save the runtime has not answered yet.
    saving: Option<String>,
    /// The file changed since it was read: the user picks which version stays.
    conflict: bool,
}

impl MarkdownDoc {
    fn from_loaded(text: String, hash: u64) -> Self {
        Self {
            saved: text.clone(),
            text,
            hash,
            saving: None,
            conflict: false,
        }
    }

    fn dirty(&self) -> bool {
        self.text != self.saved
    }

    fn on_saved(&mut self, hash: u64) {
        if let Some(saved) = self.saving.take() {
            self.saved = saved;
            self.hash = hash;
            self.conflict = false;
        }
    }

    fn on_conflict(&mut self) {
        self.saving = None;
        self.conflict = true;
    }
}

/// Where the user wanted to go while something was unsaved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Leave {
    Close,
    Select(TeamId),
    New,
}

/// What a click asks for; applied once the dialog has drawn.
enum Action {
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
    OpenInstructions,
    OpenMemory,
}

#[derive(Default)]
pub struct TeamsModal {
    /// The saved team shown; `None` while a new one is being composed.
    selected: Option<TeamId>,
    /// The roster as edited; a new team lives only here until saved.
    form: Option<SavedTeam>,
    /// The selected team's name as edited in the list.
    name: String,
    tab: Option<Tab>,
    instructions: Option<MarkdownDoc>,
    memory: Option<MarkdownDoc>,
    /// Set when `ReadTeamDetail` fails so the tabs show a Retry instead of spinning forever.
    detail_error: Option<String>,
    leaving: Option<Leave>,
    /// Copy was clicked: the copy gets selected when it arrives.
    awaiting_copy: bool,
}

impl TeamsModal {
    fn tab(&self) -> Tab {
        self.tab.unwrap_or(Tab::Members)
    }

    fn saved<'a>(&self, teams: &'a [SavedTeam]) -> Option<&'a SavedTeam> {
        let id = self.selected?;
        teams.iter().find(|t| t.id == id)
    }

    /// Whether the roster differs from the saved one; a new team always does.
    fn members_dirty(&self, teams: &[SavedTeam]) -> bool {
        match (&self.form, self.saved(teams)) {
            (Some(form), Some(saved)) => form.members != saved.members,
            (Some(_), None) => self.selected.is_none(),
            (None, _) => false,
        }
    }

    fn dirty(&self, teams: &[SavedTeam]) -> bool {
        let instructions = self.instructions.as_ref().is_some_and(MarkdownDoc::dirty);
        let memory = self.memory.as_ref().is_some_and(MarkdownDoc::dirty);
        instructions || memory || self.members_dirty(teams)
    }

    fn clear_detail(&mut self) {
        self.instructions = None;
        self.memory = None;
        self.detail_error = None;
    }

    /// Shows a saved team and asks for its files.
    fn select(&mut self, team: &SavedTeam, cmd: &impl Fn(ManagerCmd)) {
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
        // Another Xade window may have saved teams since the list was read.
        self.list_teams();
        let mut modal = match self.teams_modal.take() {
            // Already open: what is typed there stays.
            Some(modal) if modal.dirty(&self.saved_teams) => modal,
            _ => TeamsModal::default(),
        };
        modal.tab = Some(tab);
        let wanted = team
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
    fn apply_team_action(&mut self, modal: &mut TeamsModal, action: Action) -> bool {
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
            Action::OpenInstructions => {
                if let Some(id) = modal.selected {
                    self.open_team_instructions(id);
                    return self.leave_for_editor(modal);
                }
            }
            Action::OpenMemory => {
                if let Some(team) = team {
                    self.open_memory(MemoryScope::Team, Some(team_place(team)));
                    return self.leave_for_editor(modal);
                }
            }
        }
        true
    }

    /// Gets the dialogs out of an editor's way; unsaved typing keeps this one open, asking.
    /// Returns whether it stays.
    fn leave_for_editor(&mut self, modal: &mut TeamsModal) -> bool {
        self.multi_create = None;
        let dirty = modal.dirty(&self.saved_teams);
        if dirty {
            modal.leaving = Some(Leave::Close);
        }
        dirty
    }

    fn leave_team(&mut self, modal: &mut TeamsModal, to: Leave) -> bool {
        match to {
            Leave::Close => return false,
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
                    self.warn("No provider is available.");
                    return true;
                };
                let second = providers.get(1).copied().unwrap_or(first);
                let members = [first, second]
                    .map(|p| SavedTeamMember {
                        provider_id: p,
                        model_id: multi_modal::default_spec(self, p).model_id,
                        effort: Effort::Default,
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

/// A team's memory belongs to no workspace.
fn team_place(team: &SavedTeam) -> Place {
    Place {
        workspace_id: WorkspaceId(uuid::Uuid::nil()),
        cwd: PathBuf::new(),
        team: Some(TeamRef {
            id: team.id,
            name: team.name.clone(),
        }),
    }
}

/// Gives a text field a name of its own: its hint is not one.
fn named(field: egui::Response, name: &'static str) -> egui::Response {
    field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
    field
}

fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).small().color(theme::text_muted())
}

/// Draws the dialog while it is open.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(mut modal) = app.teams_modal.take() else {
        return;
    };
    let mut actions = Vec::new();
    let response = crate::widgets::modal(ctx, egui::Id::unique("teams_modal")).show(ctx, |ui| {
        ui.set_width(LIST_WIDTH + DETAIL_WIDTH);
        ui.label(theme::title("Teams", 18.0));
        ui.add_space(8.0);
        ui.horizontal_top(|ui| {
            // Without a limit the separator makes the dialog as tall as it may be.
            ui.set_max_height(BODY_HEIGHT);
            ui.allocate_ui(egui::vec2(LIST_WIDTH, BODY_HEIGHT), |ui| {
                ui.vertical(|ui| list(app, ui, &mut modal, &mut actions));
            });
            ui.separator();
            let width = ui.available_width();
            ui.allocate_ui(egui::vec2(width, BODY_HEIGHT), |ui| {
                ui.vertical(|ui| {
                    ui.set_min_size(egui::vec2(width, BODY_HEIGHT));
                    detail(app, ui, &mut modal, &mut actions);
                });
            });
        });
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().button_padding += egui::vec2(3.0, 2.0);
            if modal.leaving.is_some() {
                if ui.button("Keep editing").clicked() {
                    actions.push(Action::KeepEditing);
                }
                if ui.button("Discard").clicked() {
                    actions.push(Action::Discard);
                }
                ui.label(RichText::new("Unsaved changes.").color(theme::warn()));
            } else if ui.button("Close").clicked() {
                actions.push(Action::Go(Leave::Close));
            }
        });
    });
    if response.should_close() {
        actions.push(Action::Go(Leave::Close));
    }
    // Applied after drawing, so the result needs a frame of its own.
    if !actions.is_empty() {
        ctx.request_repaint();
    }
    // A rename leaving its field applies to the team it names, before a click selects another.
    actions.sort_by_key(|a| !matches!(a, Action::Rename));
    let mut open = true;
    for action in actions {
        open &= app.apply_team_action(&mut modal, action);
    }
    if open {
        app.teams_modal = Some(modal);
    }
}

/// One selectable row in the left teams list; highlights the active team with an accent bar.
fn team_row(ui: &mut egui::Ui, name: &str, handles: &str, picked: bool) -> egui::Response {
    let width = ui.available_width();
    let frame = egui::Frame::new()
        .fill(if picked {
            theme::bg_hover()
        } else {
            egui::Color32::TRANSPARENT
        })
        .inner_margin(egui::Margin {
            left: 10,
            right: 8,
            top: 6,
            bottom: 6,
        });
    let resp = frame
        .show(ui, |ui| {
            ui.set_min_width((width - 18.0).max(0.0));
            ui.style_mut().interaction.selectable_labels = false;
            let title = if picked {
                RichText::new(name).strong().color(theme::accent())
            } else {
                RichText::new(name).color(theme::text())
            };
            ui.add(egui::Label::new(title).truncate());
            if !handles.is_empty() {
                ui.add(egui::Label::new(muted(handles)).truncate());
            }
        })
        .response;
    let click = ui
        .interact(resp.rect, ui.scope_id().with(name), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if !picked && click.hovered() {
        ui.painter().rect_stroke(
            resp.rect,
            0.0,
            egui::Stroke::new(1.0, theme::border()),
            egui::StrokeKind::Inside,
        );
    }
    if picked {
        let bar = egui::Rect::from_min_max(
            resp.rect.min,
            egui::pos2(resp.rect.left() + 2.5, resp.rect.bottom()),
        );
        ui.painter().rect_filled(bar, 0.0, theme::accent());
    }
    click
}

/// The saved teams, and what can be done with the whole of one.
fn list(app: &App, ui: &mut egui::Ui, modal: &mut TeamsModal, actions: &mut Vec<Action>) {
    egui::ScrollArea::vertical()
        .id_salt("teams_list")
        .max_height(BODY_HEIGHT - 40.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if app.saved_teams.is_empty() && modal.form.is_none() {
                ui.label(muted("No saved teams yet."));
            }
            for team in &app.saved_teams {
                let picked = modal.selected == Some(team.id);
                let label = if picked { &modal.name } else { &team.name };
                ui.push_id(team.id, |ui| {
                    if team_row(ui, label, &teams::handle_list(&team.members), picked).clicked()
                        && !picked
                    {
                        actions.push(Action::Go(Leave::Select(team.id)));
                    }
                });
                ui.add_space(4.0);
            }
            if modal.selected.is_none() && modal.form.is_some() {
                let _ = team_row(ui, "New team (unsaved)", "", true);
            }
        });
    ui.horizontal(|ui| {
        if ui.button(icons::with(icons::NEW_SESSION, "New")).clicked() {
            actions.push(Action::Go(Leave::New));
        }
        let saved = modal.saved(&app.saved_teams).is_some();
        // A copy is made of what is saved.
        let copy = ui
            .add_enabled(saved, egui::Button::new(icons::with(icons::COPY, "Copy")))
            .on_hover_text("A new team with the same members, instructions and memory");
        if copy.clicked() {
            actions.push(Action::Copy);
        }
        let delete = egui::Button::new(icons::with(icons::TRASH, "Delete"));
        if ui.add_enabled(saved, delete).clicked() {
            actions.push(Action::Delete);
        }
    });
}

fn detail(app: &App, ui: &mut egui::Ui, modal: &mut TeamsModal, actions: &mut Vec<Action>) {
    if modal.form.is_none() {
        ui.label(muted(
            "A team keeps its models, your instructions and its own memory, to reuse in any \
             workspace.",
        ));
        return;
    }
    let saved = modal.selected.is_some();
    ui.horizontal(|ui| {
        ui.label(RichText::new(icons::MULTI).color(theme::accent()));
        if saved {
            let edit = named(
                ui.add(
                    egui::TextEdit::singleline(&mut modal.name)
                        .id_salt("team_name")
                        .desired_width(260.0),
                ),
                "Rename team",
            );
            if edit.lost_focus() {
                actions.push(Action::Rename);
            }
        } else {
            ui.label(RichText::new("New team").strong().color(theme::accent()));
        }
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        for (tab, label) in [
            (Tab::Members, "Members"),
            (Tab::Instructions, "Instructions"),
            (Tab::Memory, "Memory"),
        ] {
            // A new team has no files until it is saved.
            let enabled = saved || tab == Tab::Members;
            let button = egui::Button::selectable(modal.tab() == tab, label);
            if ui.add_enabled(enabled, button).clicked() {
                modal.tab = Some(tab);
            }
        }
    });
    ui.separator();
    match modal.tab() {
        Tab::Members => members(app, ui, modal, actions),
        Tab::Instructions => instructions(ui, modal, actions),
        Tab::Memory => memory(ui, modal, actions),
    }
}

fn members(app: &App, ui: &mut egui::Ui, modal: &mut TeamsModal, actions: &mut Vec<Action>) {
    let dirty = modal.members_dirty(&app.saved_teams);
    let new = modal.selected.is_none();
    let Some(form) = modal.form.as_mut() else {
        return;
    };
    if new {
        ui.horizontal(|ui| {
            ui.label("Name:");
            named(
                ui.add(
                    egui::TextEdit::singleline(&mut form.name)
                        .hint_text("What to call this team")
                        .desired_width(f32::INFINITY),
                ),
                "New team name",
            );
        });
        ui.add_space(6.0);
    }
    let providers = app.selectable_providers();
    let show_provider = providers.len() > 1
        || form
            .members
            .iter()
            .any(|m| !providers.contains(&m.provider_id));
    let columns = Columns::new(show_provider, MODEL_WIDTH);
    let models: Vec<&str> = form.members.iter().map(|m| m.model_id.as_str()).collect();
    let handles = assign_handles(&models);
    let can_remove = form.members.len() > 1;
    let mut remove = None;
    egui::ScrollArea::vertical()
        .id_salt("team_members")
        .max_height(BODY_HEIGHT - 180.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (i, member) in form.members.iter_mut().enumerate() {
                let usable =
                    multi_modal::usable(app, &providers, member.provider_id, &member.model_id);
                ui.horizontal(|ui| {
                    multi_modal::cell(ui, multi_modal::COL_HANDLE, |ui| {
                        let handle = handles.get(i).map_or("agent", String::as_str);
                        let handle = RichText::new(format!("#{handle}"))
                            .strong()
                            .color(theme::accent());
                        ui.add(egui::Label::new(handle).truncate());
                    });
                    let fields = MemberFields {
                        provider_id: &mut member.provider_id,
                        model_id: &mut member.model_id,
                        effort: &mut member.effort,
                    };
                    multi_modal::member_fields(app, ui, i, &providers, columns, fields);
                    if multi_modal::remove_button(ui, can_remove).clicked() {
                        remove = Some(i);
                    }
                });
                if !usable {
                    let note = "Not available here: it is kept as saved until you replace it.";
                    ui.label(RichText::new(note).small().color(theme::warn()));
                }
                ui.add_space(4.0);
            }
        });
    if let Some(i) = remove {
        form.members.remove(i);
    }
    ui.horizontal(|ui| {
        if ui
            .button(icons::with(icons::NEW_SESSION, "Add model"))
            .clicked()
        {
            if let Some(provider) = form
                .members
                .last()
                .map(|m| m.provider_id)
                .or_else(|| providers.first().copied())
            {
                form.members.push(SavedTeamMember {
                    provider_id: provider,
                    model_id: multi_modal::default_spec(app, provider).model_id,
                    effort: Effort::Default,
                });
            }
        }
        let valid = xade_core::validate_team(form).is_ok();
        if ui
            .add_enabled(dirty && valid, header::primary_button("Save"))
            .clicked()
        {
            actions.push(Action::SaveMembers);
        }
    });
    ui.add_space(4.0);
    ui.label(muted(
        "Handles follow this order. Auto mode is chosen for each session and is not saved.",
    ));
}

fn show_detail_error(ui: &mut egui::Ui, message: &str, actions: &mut Vec<Action>) {
    ui.add_space(16.0);
    ui.label(RichText::new(message).color(theme::danger()));
    ui.add_space(8.0);
    if ui.button("Retry").clicked() {
        actions.push(Action::Reload);
    }
}

fn instructions(ui: &mut egui::Ui, modal: &mut TeamsModal, actions: &mut Vec<Action>) {
    let Some(i) = modal.instructions.as_mut() else {
        if let Some(err) = &modal.detail_error {
            show_detail_error(ui, err, actions);
        } else {
            loading::show_over(ui, ui.available_rect_before_wrap(), "Loading the team");
        }
        return;
    };
    if i.conflict {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("instructions.md changed since it was opened here.")
                    .color(theme::warn()),
            );
            if ui
                .button("Reload")
                .on_hover_text("Drop what is typed here and show the file")
                .clicked()
            {
                actions.push(Action::Reload);
            }
            if ui
                .button("Overwrite")
                .on_hover_text("Replace the file with what is typed here")
                .clicked()
            {
                actions.push(Action::SaveInstructions { overwrite: true });
            }
        });
    }
    egui::ScrollArea::vertical()
        .id_salt("team_instructions")
        .max_height(BODY_HEIGHT - 150.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            named(
                ui.add(
                    egui::TextEdit::multiline(&mut i.text)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(18)
                        .hint_text(
                            "Who does what, who leads, how to work together.\n\
                         For example: #opus-1 leads and reviews; #sonnet-1 implements.",
                        ),
                ),
                "Team instructions",
            );
        });
    let dirty = i.text != i.saved;
    ui.horizontal(|ui| {
        let can_save = dirty && i.saving.is_none() && !i.conflict;
        if ui
            .add_enabled(can_save, header::primary_button("Save"))
            .clicked()
        {
            actions.push(Action::SaveInstructions { overwrite: false });
        }
        let open = egui::Button::new(icons::with(icons::EXTERNAL_LINK, "Open in editor"));
        if ui
            .add_enabled(!dirty, open)
            .on_disabled_hover_text("Save first")
            .clicked()
        {
            actions.push(Action::OpenInstructions);
        }
        ui.label(muted(
            "Sent at the top of each member's first prompt: new sessions only.",
        ));
    });
}

fn memory(ui: &mut egui::Ui, modal: &mut TeamsModal, actions: &mut Vec<Action>) {
    let Some(doc) = modal.memory.as_mut() else {
        if let Some(err) = &modal.detail_error {
            show_detail_error(ui, err, actions);
        } else {
            loading::show_over(ui, ui.available_rect_before_wrap(), "Loading the team");
        }
        return;
    };
    if doc.conflict {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Team memory changed since it was opened here.").color(theme::warn()),
            );
            if ui
                .button("Reload")
                .on_hover_text("Drop what is typed here and show the file")
                .clicked()
            {
                actions.push(Action::Reload);
            }
            if ui
                .button("Overwrite")
                .on_hover_text("Replace the file with what is typed here")
                .clicked()
            {
                actions.push(Action::SaveMemory { overwrite: true });
            }
        });
    }
    let bytes = doc.text.trim().len();
    let over = bytes > MAX_SCOPE_BYTES;
    let kib = |b: usize| b as f32 / 1024.0;
    let status = if over {
        format!(
            "{:.1} / {:.0} KB \u{b7} over the 4 KB cap — text past 4 KB is truncated on turn 1",
            kib(bytes),
            kib(MAX_SCOPE_BYTES),
        )
    } else {
        format!(
            "{:.1} / {:.0} KB \u{b7} sent on each new team session's first prompt; keep concise and skip secrets",
            kib(bytes),
            kib(MAX_SCOPE_BYTES),
        )
    };
    ui.label(RichText::new(status).small().color(if over {
        theme::warn()
    } else {
        theme::text_muted()
    }));
    egui::ScrollArea::vertical()
        .id_salt("team_memory")
        .max_height(BODY_HEIGHT - 170.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            named(
                ui.add(
                    egui::TextEdit::multiline(&mut doc.text)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(16)
                        .hint_text(
                            "Shared notes this team remembers across sessions (plain markdown).\n\
                             For example: how to run tests, staging access steps, or recurring conventions.",
                        ),
                ),
                "Team memory",
            );
        });
    let dirty = doc.dirty();
    ui.horizontal(|ui| {
        let can_save = dirty && doc.saving.is_none() && !doc.conflict;
        if ui
            .add_enabled(can_save, header::primary_button("Save"))
            .clicked()
        {
            actions.push(Action::SaveMemory { overwrite: false });
        }
        let open = egui::Button::new(icons::with(icons::EXTERNAL_LINK, "Open in editor"));
        if ui
            .add_enabled(!dirty, open)
            .on_disabled_hover_text("Save first")
            .clicked()
        {
            actions.push(Action::OpenMemory);
        }
        ui.label(muted("Models can also propose additions here."));
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use xade_core::ProviderId;

    fn team(name: &str) -> SavedTeam {
        SavedTeam {
            id: TeamId::new(),
            name: name.into(),
            members: vec![SavedTeamMember {
                provider_id: ProviderId::Claude,
                model_id: "m".into(),
                effort: Effort::Default,
            }],
        }
    }

    #[test]
    fn typing_survives_reports_and_a_conflict_waits_for_a_choice() {
        let saved = team("QA");
        let sent = std::cell::RefCell::new(Vec::new());
        let cmd = |c| sent.borrow_mut().push(c);
        let mut modal = TeamsModal::default();
        modal.select(&saved, &cmd);
        assert!(matches!(sent.borrow()[..], [ManagerCmd::ReadTeamDetail(_)]));
        let all = std::slice::from_ref(&saved);
        assert!(!modal.dirty(all));

        modal.on_detail(saved.id, "file".into(), 1, String::new(), 0);
        modal.instructions.as_mut().unwrap().text = "typed".into();
        assert!(modal.dirty(all));
        modal.on_detail(saved.id, "reread".into(), 2, String::new(), 0);
        assert_eq!(modal.instructions.as_ref().unwrap().text, "typed");

        modal.instructions.as_mut().unwrap().saving = Some("typed".into());
        modal.on_instructions_conflict(saved.id);
        let i = modal.instructions.as_ref().unwrap();
        assert!(i.conflict && i.saving.is_none() && modal.dirty(all));
        modal.instructions.as_mut().unwrap().saving = Some("typed".into());
        modal.on_instructions_saved(saved.id, 3);
        assert!(!modal.dirty(all));
        // Another team's reports change nothing.
        modal.on_detail(TeamId::new(), "other".into(), 4, String::new(), 0);
        assert_eq!(modal.instructions.as_ref().unwrap().text, "typed");
    }

    #[test]
    fn an_untouched_roster_follows_a_save_made_elsewhere_and_an_edited_one_stays() {
        let before = team("QA");
        let mut after = before.clone();
        after.members[0].effort = Effort::High;
        after.name = "QA 2".into();
        let cmd = |_| {};
        for edited in [false, true] {
            let mut modal = TeamsModal::default();
            modal.select(&before, &cmd);
            if edited {
                modal.form.as_mut().unwrap().members[0].model_id = "mine".into();
            }
            modal.on_team_saved(Some(&before), &after, &cmd);
            let form = modal.form.as_ref().unwrap();
            assert_eq!(form.members != after.members, edited);
            assert_eq!(modal.name, "QA 2");
        }
        // Deleting the shown team moves on to another.
        let mut modal = TeamsModal::default();
        modal.select(&before, &cmd);
        modal.on_team_deleted(before.id, std::slice::from_ref(&after), &cmd);
        assert_eq!(modal.selected, Some(after.id));
        modal.on_team_deleted(after.id, &[], &cmd);
        assert!(modal.selected.is_none() && modal.form.is_none());
    }
}
