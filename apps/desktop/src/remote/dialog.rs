//! The Remote Relay modal: start sharing, pair by QR (or a pasted answer), confirm the code.

use egui::RichText;
use xade_remote::{format_sas_code, AnswerPayload};

use super::relay::{Seed, SeedMulti, SeedSession};
use super::{Ctl, Deps, Failure, Phase};
use crate::app::App;
use crate::settings::theme;
use crate::ui::controls;

/// Dark modules of a QR code, row by row.
pub struct QrMatrix {
    width: usize,
    dark: Vec<bool>,
}

fn qr_matrix(url: &str) -> Option<QrMatrix> {
    let code = qrcode::QrCode::new(url.as_bytes()).ok()?;
    Some(QrMatrix {
        width: code.width(),
        dark: code
            .to_colors()
            .into_iter()
            .map(|c| c == qrcode::Color::Dark)
            .collect(),
    })
}

/// Black on white whatever the theme: cameras scan that, dark mode included.
fn paint_qr(ui: &mut egui::Ui, m: &QrMatrix, side: f32) {
    const QUIET: usize = 4;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, theme::QR_LIGHT);
    let cells = (m.width + 2 * QUIET) as f32;
    let cell = (side / cells).floor().max(1.0);
    let used = cell * cells;
    let origin = rect.min + egui::vec2((side - used) / 2.0, (side - used) / 2.0);
    for (i, dark) in m.dark.iter().enumerate() {
        if !*dark {
            continue;
        }
        let (x, y) = ((i % m.width + QUIET) as f32, (i / m.width + QUIET) as f32);
        let min = origin + egui::vec2(x * cell, y * cell);
        painter.rect_filled(
            egui::Rect::from_min_size(min, egui::vec2(cell, cell)),
            0.0,
            theme::QR_DARK,
        );
    }
}

/// What the phone's page offers to copy: the bare payload, or the `ans=` part of its link.
fn parse_answer(text: &str) -> Option<AnswerPayload> {
    let t = text.trim();
    let t = t.rsplit_once("ans=").map_or(t, |(_, a)| a);
    AnswerPayload::unpack(t.split('&').next().unwrap_or(t)).ok()
}

/// The sessions open right now, so the relay starts knowing them.
fn seed(app: &App) -> Seed {
    let one = |id, vm: &crate::app::SessionVm| SeedSession {
        id,
        status: vm.status.clone(),
        pending: vm
            .pending_permission
            .as_ref()
            .map(|p| xade_remote::RemotePermission {
                request_id: p.request_id.clone(),
                session_id: id.0.to_string(),
                tool_name: p.tool_name.clone(),
                summary: crate::chat::rich::tool_card::summary(&p.tool_name, &p.input_json),
            }),
    };
    let singles = app
        .sessions
        .iter()
        .filter(|(_, vm)| vm.session.multi_session_id.is_none())
        .map(|(id, vm)| one(*id, vm))
        .collect();
    let multis = app
        .multi_sessions
        .iter()
        .map(|(mid, m)| SeedMulti {
            id: *mid,
            members: m
                .member_ids
                .iter()
                .filter_map(|sid| {
                    let vm = app.sessions.get(sid)?;
                    Some((one(*sid, vm), vm.session.agent_handle.clone()?))
                })
                .collect(),
        })
        .collect();
    Seed { singles, multis }
}

pub fn start(app: &mut App, ctx: &egui::Context) {
    let deps = Deps {
        reader: app.reader.clone(),
        writer: app.writer.clone(),
        cmd_tx: app.cmd_tx.clone(),
    };
    let seed = seed(app);
    let rt = app.rt.clone();
    app.remote.start(&rt, ctx, deps, seed);
}

enum Action {
    Start,
    Stop,
    Ctl(Ctl),
}

/// Draws the modal while `app.remote.open`; Close, Esc or a click outside only hides it.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let phase = app.remote.phase();
    // The code must never go unseen: the pairing waits on the user's answer to it.
    let awaiting = matches!(phase, Phase::Awaiting { .. });
    if awaiting && !app.remote.was_awaiting {
        app.remote.open = true;
    }
    app.remote.was_awaiting = awaiting;
    if !app.remote.open {
        return;
    }
    let t = &crate::i18n::t().windows;
    if let Phase::Waiting { qr_url, .. } = &phase {
        if app.remote.qr.as_ref().is_none_or(|(u, _)| u != qr_url) {
            app.remote.qr = qr_matrix(qr_url).map(|m| (qr_url.clone(), m));
        }
        // The countdown moves.
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }
    let mut action = None;
    let mut close = false;
    let resp = crate::ui::modal(ctx, egui::Id::unique("remote_relay")).show(ctx, |ui| {
        ui.set_width(380.0);
        close = crate::ui::modal_header(ui, theme::title(icons_title(t.remote_title), 20.0));
        ui.add_space(8.0);
        match &phase {
            Phase::Idle => {
                super::how::paint_link(ui);
                ui.add_space(8.0);
                super::how::steps(ui, t.remote_how);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(t.remote_idle_note)
                        .small()
                        .color(theme::text_muted()),
                );
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    if ui.add(controls::primary_button(t.remote_start)).clicked() {
                        action = Some(Action::Start);
                    }
                });
            }
            Phase::Starting => {
                ui.label(RichText::new(t.remote_starting).color(theme::text_muted()));
            }
            Phase::Connecting => {
                ui.label(RichText::new(t.remote_connecting).color(theme::text_muted()));
                ui.add_space(4.0);
                ui.label(
                    RichText::new(t.remote_connecting_note)
                        .small()
                        .color(theme::text_muted()),
                );
                ui.add_space(8.0);
                if ui.button(t.remote_stop).clicked() {
                    action = Some(Action::Stop);
                }
            }
            Phase::Waiting {
                expires_at,
                paste_until,
                ..
            } => {
                let now = std::time::Instant::now();
                let qr_live = now < *expires_at;
                // Past its TTL the QR's link no longer works: hide it, but keep the paste field.
                if qr_live {
                    ui.label(RichText::new(t.remote_scan).color(theme::text_muted()));
                    ui.add_space(8.0);
                    ui.vertical_centered(|ui| {
                        if let Some((_, m)) = &app.remote.qr {
                            paint_qr(ui, m, 232.0);
                        }
                    });
                }
                let status = if qr_live {
                    (t.remote_expires)(expires_at.saturating_duration_since(now).as_secs())
                } else {
                    (t.remote_paste_expires)(paste_until.saturating_duration_since(now).as_secs())
                };
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(status).color(theme::text_muted()));
                    if ui.button(t.remote_regenerate).clicked() {
                        action = Some(Action::Ctl(Ctl::Regenerate));
                    }
                });
                ui.add_space(8.0);
                ui.separator();
                ui.label(RichText::new(t.remote_manual_label).color(theme::text_muted()));
                ui.horizontal(|ui| {
                    let edit = egui::TextEdit::singleline(&mut app.remote.manual)
                        .desired_width(ui.available_width() - 80.0);
                    if ui.add(edit).changed() {
                        app.remote.manual_invalid = false;
                    }
                    if ui
                        .add(controls::primary_button(t.remote_manual_pair))
                        .clicked()
                    {
                        match parse_answer(&app.remote.manual) {
                            Some(a) => action = Some(Action::Ctl(Ctl::Manual(a))),
                            None => app.remote.manual_invalid = true,
                        }
                    }
                });
                if app.remote.manual_invalid {
                    ui.label(RichText::new(t.remote_manual_invalid).color(theme::danger()));
                }
                ui.add_space(8.0);
                if ui.button(t.remote_stop).clicked() {
                    action = Some(Action::Stop);
                }
            }
            Phase::Awaiting { code } => {
                ui.label(theme::title(t.remote_confirm_title, 16.0));
                ui.add_space(8.0);
                let spaced: Vec<String> = format_sas_code(*code)
                    .chars()
                    .map(|c| c.to_string())
                    .collect();
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(spaced.join(" "))
                            .size(44.0)
                            .monospace()
                            .strong()
                            .color(theme::accent()),
                    );
                });
                ui.add_space(8.0);
                ui.label(RichText::new(t.remote_confirm_note).color(theme::warn()));
                ui.add_space(12.0);
                crate::ui::modal_actions(ui, |ui| {
                    if ui.add(controls::primary_button(t.remote_allow)).clicked() {
                        action = Some(Action::Ctl(Ctl::Approve));
                    }
                    if ui.button(t.remote_reject).clicked() {
                        action = Some(Action::Ctl(Ctl::Reject));
                    }
                });
            }
            Phase::Connected { sessions, .. } => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("\u{25CF}").color(theme::ok()));
                    ui.label(theme::title(t.remote_connected, 16.0));
                });
                ui.add_space(4.0);
                ui.label((t.remote_sessions_shared)(*sessions));
                ui.label(RichText::new(t.remote_awake_note).color(theme::text_muted()));
                ui.add_space(12.0);
                if ui.button(t.remote_disconnect).clicked() {
                    action = Some(Action::Stop);
                }
            }
            Phase::Reconnecting => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("\u{25CF}").color(theme::warn()));
                    ui.label(theme::title(t.remote_reconnecting, 16.0));
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(t.remote_reconnecting_note)
                        .small()
                        .color(theme::text_muted()),
                );
                ui.add_space(12.0);
                if ui.button(t.remote_disconnect).clicked() {
                    action = Some(Action::Stop);
                }
            }
            Phase::Disconnected | Phase::Expired | Phase::Failed(_) => {
                let (msg, detail) = match &phase {
                    Phase::Failed(Failure::NoLan) => (t.remote_failed, Some(t.remote_no_lan)),
                    Phase::Failed(Failure::Unreachable) => {
                        (t.remote_failed, Some(t.remote_unreachable))
                    }
                    Phase::Failed(Failure::Other(e)) => (t.remote_failed, Some(e.as_str())),
                    Phase::Disconnected => (t.remote_phone_disconnected, None),
                    _ => (t.remote_expired, None),
                };
                ui.label(RichText::new(msg).color(theme::danger()));
                if let Some(d) = detail {
                    ui.label(RichText::new(d).small().color(theme::text_muted()));
                }
                ui.add_space(12.0);
                if ui
                    .add(controls::primary_button(t.remote_try_again))
                    .clicked()
                {
                    action = Some(Action::Start);
                }
            }
        }
    });
    match action {
        Some(Action::Start) => start(app, ctx),
        Some(Action::Stop) => app.remote.stop(),
        Some(Action::Ctl(c)) => app.remote.send(c),
        None => {}
    }
    if close || resp.should_close() {
        app.remote.open = false;
    }
}

fn icons_title(text: &str) -> String {
    crate::ui::icons::with(crate::ui::icons::REMOTE_RELAY, text)
}
