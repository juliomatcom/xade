//! The member tabs and the sub-bar under them.

use super::*;

/// Draws one clickable tab container whose selected/hover highlight wraps its entire contents
/// (`status dot + provider icon + handle`, or `Team`).
pub(super) fn tab_item(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    selected: bool,
    body: impl FnOnce(&mut egui::Ui),
) -> bool {
    let mut prepared = egui::Frame::new()
        .corner_radius(egui::CornerRadius::same(theme::CHIP_RADIUS))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .begin(ui);
    prepared
        .content_ui
        .style_mut()
        .interaction
        .selectable_labels = false;
    prepared.content_ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        body(ui);
    });
    let rect = prepared.allocate_space(ui).rect;
    let resp = ui
        .interact(rect, ui.make_persistent_id(id_salt), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if selected {
        prepared.frame.fill = theme::bg_active();
    } else if resp.hovered() {
        prepared.frame.fill = theme::bg_hover();
    }
    prepared.paint(ui);
    resp.clicked()
}

/// Width of a tab's label in the body font the tab row draws it with.
fn tab_label_width(ui: &egui::Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, theme::text())
        .size()
        .x
}

pub(super) fn tab_bar(
    ui: &mut egui::Ui,
    vm: &mut MultiSessionVm,
    members: &HashMap<SessionId, SessionVm>,
) {
    let tw = &crate::i18n::t().windows;
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            let width = ui.available_width();
            ui.set_width(width);
            // Right-align the whole pill row inside the pane, keeping token order.
            let mut widths = vec![16.0 + tab_label_width(ui, tw.multi_tab_team)];
            for &sid in &vm.member_ids {
                let Some(m) = members.get(&sid) else {
                    continue;
                };
                let handle = m.session.agent_handle.as_deref().unwrap_or("agent");
                let label = if m.status == SessionStatus::NeedsApproval {
                    format!("#{handle} !")
                } else {
                    format!("#{handle}")
                };
                let has_icon = conversation::cli_symbol(ui.ctx(), m.session.provider_id).is_some();
                widths.push(
                    16.0 + 10.0
                        + 5.0
                        + if has_icon { 12.0 + 5.0 } else { 0.0 }
                        + tab_label_width(ui, &label),
                );
            }
            let total = widths.iter().sum::<f32>()
                + ui.spacing().item_spacing.x * widths.len().saturating_sub(1) as f32;
            let leading = (width - total).max(0.0);
            ui.horizontal_wrapped(|ui| {
                if leading > 0.0 {
                    ui.add_space(leading);
                }
                if tab_item(
                    ui,
                    ("multi_tab_team", vm.multi.id),
                    vm.active_tab == MultiTab::Team,
                    |ui| {
                        ui.label(RichText::new(tw.multi_tab_team).strong());
                    },
                ) {
                    vm.active_tab = MultiTab::Team;
                }
                for &sid in &vm.member_ids {
                    let Some(m) = members.get(&sid) else {
                        continue;
                    };
                    let handle = m.session.agent_handle.as_deref().unwrap_or("agent");
                    let selected = vm.active_tab == MultiTab::Member(sid);
                    let needs_approval = m.status == SessionStatus::NeedsApproval;
                    let label = if needs_approval {
                        RichText::new(format!("#{handle} !"))
                            .color(theme::warn())
                            .strong()
                    } else if matches!(m.status, SessionStatus::Error(_)) {
                        RichText::new(format!("#{handle}")).color(theme::danger())
                    } else {
                        RichText::new(format!("#{handle}"))
                    };
                    if tab_item(ui, ("multi_tab_member", vm.multi.id, sid), selected, |ui| {
                        session::status_dot(ui, &m.shown_status());
                        if let Some(tex) = conversation::cli_symbol(ui.ctx(), m.session.provider_id)
                        {
                            ui.add(
                                egui::Image::new(&tex)
                                    .tint(conversation::symbol_tint(m.session.provider_id))
                                    .fit_to_exact_size(egui::vec2(12.0, 12.0)),
                            );
                        }
                        ui.label(label);
                    }) {
                        vm.active_tab = MultiTab::Member(sid);
                    }
                }
            });
        });
}

pub(super) fn member_subbar(ui: &mut egui::Ui, member: &mut SessionVm, env: &Env) {
    let tw = &crate::i18n::t().windows;
    let found = env
        .providers
        .iter()
        .find(|p| p.id() == member.session.provider_id);
    let model_label = found
        .and_then(|p| {
            p.models()
                .into_iter()
                .find(|m| m.id == member.session.model_id)
        })
        .map_or_else(|| member.session.model_id.clone(), |m| m.label);
    let mut efforts = vec![Effort::Default];
    if let Some(p) = found {
        let extra = p
            .models()
            .into_iter()
            .find(|m| m.id == member.session.model_id)
            .map(|m| m.effort_levels)
            .unwrap_or_else(|| p.effort_levels());
        for e in extra {
            if !efforts.contains(&e) {
                efforts.push(e);
            }
        }
    }
    egui::Frame::new()
        .fill(theme::bg_app())
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(model_label).small().strong());
                ui.label(
                    RichText::new(tw.multi_locked)
                        .small()
                        .color(theme::text_muted()),
                );
                let mut effort = member.session.effort;
                egui::ComboBox::from_id_salt(("member_effort", member.session.id))
                    .selected_text(effort_name(effort))
                    .width(72.0)
                    .show_ui(ui, |ui| {
                        for e in efforts {
                            ui.selectable_value(&mut effort, e, effort_name(e));
                        }
                    })
                    .response
                    .on_hover_text(tw.multi_thinking_tip);
                if effort != member.session.effort {
                    member.session.effort = effort;
                    let _ = env.cmd_tx.send(ManagerCmd::SetEffort {
                        session_id: member.session.id,
                        effort,
                    });
                }
                let on = member.session.auto_mode;
                let (auto_text, fill, fg) = if on {
                    (
                        icons::with(icons::AUTO, tw.auto_on),
                        theme::ok_bg(),
                        theme::ok(),
                    )
                } else {
                    (
                        icons::with(icons::AUTO, tw.auto_off),
                        theme::bg_button(),
                        theme::text_muted(),
                    )
                };
                let pill = egui::Button::new(RichText::new(auto_text).small().color(fg))
                    .fill(fill)
                    .stroke(egui::Stroke::NONE);
                if ui.add(pill).clicked() {
                    member.session.auto_mode = !on;
                    let _ = env.cmd_tx.send(ManagerCmd::SetAutoMode {
                        session_id: member.session.id,
                        on: member.session.auto_mode,
                    });
                }
                if matches!(
                    member.status,
                    SessionStatus::Streaming | SessionStatus::NeedsApproval
                ) && ui
                    .add(controls::stop_button(
                        RichText::new(icons::with(icons::STOP, tw.multi_stop)).small(),
                    ))
                    .clicked()
                {
                    let _ = env.cmd_tx.send(ManagerCmd::Interrupt {
                        session_id: member.session.id,
                    });
                }
            });
        });
}

pub(super) fn effort_name(e: Effort) -> &'static str {
    let tw = &crate::i18n::t().windows;
    match e {
        Effort::Default => tw.effort_default,
        Effort::Low => tw.effort_low,
        Effort::Medium => tw.effort_medium,
        Effort::High => tw.effort_high,
        Effort::XHigh => tw.effort_xhigh,
        Effort::Max => tw.effort_max,
    }
}
