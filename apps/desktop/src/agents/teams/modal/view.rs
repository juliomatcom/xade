//! Drawing the teams dialog.

use super::*;

/// A team's memory belongs to no workspace.
pub(super) fn team_place(team: &SavedTeam) -> Place {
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
pub(super) fn named(field: egui::Response, name: &'static str) -> egui::Response {
    field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
    field
}

pub(super) fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).small().color(theme::text_muted())
}

/// Draws the dialog while it is open.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(mut modal) = app.teams_modal.take() else {
        return;
    };
    let mut actions = Vec::new();
    let response = crate::ui::modal(ctx, egui::Id::unique("teams_modal")).show(ctx, |ui| {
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
pub(super) fn team_row(
    ui: &mut egui::Ui,
    name: &str,
    handles: &str,
    picked: bool,
) -> egui::Response {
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
pub(super) fn list(
    app: &App,
    ui: &mut egui::Ui,
    modal: &mut TeamsModal,
    actions: &mut Vec<Action>,
) {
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

pub(super) fn detail(
    app: &App,
    ui: &mut egui::Ui,
    modal: &mut TeamsModal,
    actions: &mut Vec<Action>,
) {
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

pub(super) fn members(
    app: &App,
    ui: &mut egui::Ui,
    modal: &mut TeamsModal,
    actions: &mut Vec<Action>,
) {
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
            .add_enabled(dirty && valid, controls::primary_button("Save"))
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

pub(super) fn show_detail_error(ui: &mut egui::Ui, message: &str, actions: &mut Vec<Action>) {
    ui.add_space(16.0);
    ui.label(RichText::new(message).color(theme::danger()));
    ui.add_space(8.0);
    if ui.button("Retry").clicked() {
        actions.push(Action::Reload);
    }
}

pub(super) fn instructions(ui: &mut egui::Ui, modal: &mut TeamsModal, actions: &mut Vec<Action>) {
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
            .add_enabled(can_save, controls::primary_button("Save"))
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

pub(super) fn memory(ui: &mut egui::Ui, modal: &mut TeamsModal, actions: &mut Vec<Action>) {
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
            .add_enabled(can_save, controls::primary_button("Save"))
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
