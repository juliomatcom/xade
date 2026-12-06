//! Composite Multi-Session window: shared Team feed + per-member tabs + unified `#handle:` composer.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use egui::{Key, Modifiers, RichText};
use egui_commonmark::CommonMarkCache;
use xade_core::{
    parse_user_target, split_broadcast_segments, Effort, MultiSession, MultiSessionId, ProviderId,
    Role, SavedTeam, SessionId, SessionStatus, TeamId, TeamMessage, TeamMessageKind, TextSegment,
};
use xade_runtime::{ManagerCmd, TeamRef};

use crate::agents::memory::card::{self, Chat};
use crate::agents::memory::{self, Place, SharedMemory};
use crate::agents::teams;
use crate::app::SessionVm;
use crate::chat::media::MediaCache;
use crate::chat::rich::blocks::RichBlocksCache;
use crate::chat::rich::message::RichView;
use crate::chat::rich::path_links::PathLinks;
use crate::chat::{composer, conversation};
use crate::icons;
use crate::settings::config::SendMode;
use crate::settings::keymap::{self, Action};
use crate::settings::theme;
use crate::widgets::scroll_list::{self, RowSpec};
use crate::widgets::scroll_nav;
use crate::widgets::working;
use crate::windows::header;
use crate::windows::session::{self, ViewOut};
use crate::workspace::{Env, WindowKind};

/// Matches standalone `composer.rs` input sizing and button geometry.
const INPUT_MIN_ROWS: usize = 2;
const INPUT_MAX_ROWS: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MultiTab {
    #[default]
    Team,
    Member(SessionId),
}

pub struct MultiSessionVm {
    pub multi: MultiSession,
    pub cwd: PathBuf,
    /// Ordered team member session ids (each member's `SessionVm` lives in `App.sessions`).
    pub member_ids: Vec<SessionId>,
    pub team_messages: Vec<TeamMessage>,
    pub active_tab: MultiTab,
    pub input: String,
    pub handle_popup_sel: usize,
    pub handle_popup_dismissed: bool,
    pub handle_popup_rect: Option<egui::Rect>,
    pub mention: crate::chat::mention::MentionState,
    pub attach_note: Option<(String, std::time::Instant)>,
    pub broadcasts_paused: bool,
    pub paused_hops: u32,
    pub renaming: Option<String>,
    /// The saved team this is one of, kept by `App::sync_team_links`.
    pub saved_team: Option<TeamRef>,
    /// The name being typed to save this one-off team.
    pub naming_team: Option<String>,
    /// The name field takes the keyboard on its next frame.
    focus_team_name: bool,
    pub path_links: PathLinks,
    pub rich_blocks: RichBlocksCache,
    pub scroll_to_end: bool,
    pub focus_input: bool,
    pub collapsed: bool,
    pub window_rect: Option<egui::Rect>,
    pub apply_rect: Option<egui::Rect>,
    /// The Team feed, rebuilt only when a message arrives.
    pub feed: FeedCache,
    /// Heights of the Team feed's rows, so only those on screen are drawn.
    pub row_heights: crate::widgets::scroll_list::VirtualHeights,
}

impl MultiSessionVm {
    /// Opens the header's name field, filled with the title.
    pub fn begin_naming_team(&mut self) {
        if self.saved_team.is_none() && self.naming_team.is_none() {
            self.naming_team = Some(self.multi.title.clone());
            self.collapsed = false;
            self.focus_team_name = true;
        }
    }

    pub fn new(
        multi: MultiSession,
        cwd: PathBuf,
        member_ids: Vec<SessionId>,
        team_messages: Vec<TeamMessage>,
    ) -> Self {
        Self {
            multi,
            cwd,
            member_ids,
            team_messages,
            active_tab: MultiTab::Team,
            input: String::new(),
            handle_popup_sel: 0,
            handle_popup_dismissed: false,
            handle_popup_rect: None,
            mention: crate::chat::mention::MentionState::default(),
            attach_note: None,
            broadcasts_paused: false,
            paused_hops: 0,
            renaming: None,
            saved_team: None,
            naming_team: None,
            focus_team_name: false,
            path_links: PathLinks::default(),
            rich_blocks: RichBlocksCache::default(),
            scroll_to_end: false,
            focus_input: false,
            collapsed: false,
            window_rect: None,
            apply_rect: None,
            feed: FeedCache::default(),
            row_heights: Default::default(),
        }
    }

    /// Aggregate status across members: NeedsApproval > Streaming > Error > Idle.
    pub fn aggregate_status(&self, sessions: &HashMap<SessionId, SessionVm>) -> SessionStatus {
        let mut any_streaming = false;
        let mut first_error = None;
        for sid in &self.member_ids {
            if let Some(vm) = sessions.get(sid) {
                match &vm.status {
                    SessionStatus::NeedsApproval => return SessionStatus::NeedsApproval,
                    SessionStatus::Streaming | SessionStatus::Starting => any_streaming = true,
                    SessionStatus::Error(e) if first_error.is_none() => {
                        first_error = Some(e.clone())
                    }
                    _ => {}
                }
            }
        }
        if any_streaming {
            SessionStatus::Streaming
        } else if let Some(e) = first_error {
            SessionStatus::Error(e)
        } else {
            SessionStatus::Idle
        }
    }
}

pub fn show(
    ui: &mut egui::Ui,
    vm: &mut MultiSessionVm,
    members: &mut HashMap<SessionId, SessionVm>,
    md_cache: &mut CommonMarkCache,
    env: &Env,
    maximized: bool,
) -> ViewOut {
    let mut out = ViewOut::default();
    let any_busy = vm.member_ids.iter().any(|id| {
        members.get(id).is_some_and(|m| {
            matches!(
                m.status,
                SessionStatus::Streaming | SessionStatus::NeedsApproval
            )
        })
    });
    let agg_status = vm.aggregate_status(members);
    header(ui, vm, members, env, &agg_status, maximized, &mut out);
    if vm.collapsed {
        return out;
    }

    tab_bar(ui, vm, members);
    if vm.broadcasts_paused {
        paused_banner(ui, vm, env);
    }

    // Unified bottom composer stays visible on both Team and Member tabs.
    let handles: Vec<String> = vm
        .member_ids
        .iter()
        .filter_map(|id| members.get(id)?.session.agent_handle.clone())
        .collect();
    egui::Panel::bottom(("multi_composer", vm.multi.id))
        .resizable(false)
        .frame(
            egui::Frame::new()
                .fill(theme::bg_window())
                .stroke(egui::Stroke::new(1.0, theme::border()))
                .inner_margin(egui::Margin::same(8)),
        )
        .show(ui, |ui| {
            if let MultiTab::Member(sid) = vm.active_tab {
                if let Some(member) = members.get_mut(&sid) {
                    session::banner(ui, member, env);
                    member.transcript.sync(&member.messages);
                    composer::cost_notes(ui, member, env);
                }
            }
            unified_composer(ui, vm, &handles, members, any_busy, env, &mut out);
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ui, |ui| match vm.active_tab {
            MultiTab::Team => {
                approval_jump_strip(ui, vm, members);
                out.open_file = team_feed(ui, vm, members, &handles, md_cache, env.media);
            }
            MultiTab::Member(sid) => {
                if let Some(member) = members.get_mut(&sid) {
                    member_subbar(ui, member, env);
                    out.open_file = conversation::show(ui, member, md_cache, env.media);
                }
            }
        });
    out
}

fn paused_banner(ui: &mut egui::Ui, vm: &MultiSessionVm, env: &Env) {
    egui::Frame::new()
        .fill(theme::bg_raised())
        .stroke(egui::Stroke::new(1.0, theme::warn()))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} Broadcast auto-delivery paused after {} consecutive hops.",
                        icons::WARNING,
                        vm.paused_hops
                    ))
                    .color(theme::warn()),
                );
                if ui.button("Resume broadcasts").clicked() {
                    let _ = env.cmd_tx.send(ManagerCmd::ResumeMultiBroadcasts {
                        multi_id: vm.multi.id,
                    });
                }
            });
        });
}

fn approval_jump_strip(
    ui: &mut egui::Ui,
    vm: &mut MultiSessionVm,
    members: &HashMap<SessionId, SessionVm>,
) {
    let awaiting: Vec<(SessionId, String)> = vm
        .member_ids
        .iter()
        .filter_map(|&sid| {
            let m = members.get(&sid)?;
            (m.status == SessionStatus::NeedsApproval)
                .then(|| (sid, m.session.agent_handle.clone().unwrap_or_default()))
        })
        .collect();
    if awaiting.is_empty() {
        return;
    }
    egui::Frame::new()
        .fill(theme::bg_raised())
        .stroke(egui::Stroke::new(1.0, theme::warn()))
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("{} Awaiting approval:", icons::WARNING))
                        .small()
                        .color(theme::warn()),
                );
                for (sid, handle) in awaiting {
                    if ui.small_button(format!("Review #{handle}")).clicked() {
                        vm.active_tab = MultiTab::Member(sid);
                    }
                }
            });
        });
}

fn header_cli_providers(
    member_ids: &[SessionId],
    members: &HashMap<SessionId, SessionVm>,
) -> Vec<ProviderId> {
    let mut out = Vec::new();
    for sid in member_ids {
        if let Some(m) = members.get(sid) {
            if !out.contains(&m.session.provider_id) {
                out.push(m.session.provider_id);
            }
        }
    }
    out
}

fn header(
    ui: &mut egui::Ui,
    vm: &mut MultiSessionVm,
    members: &HashMap<SessionId, SessionVm>,
    env: &Env,
    agg_status: &SessionStatus,
    maximized: bool,
    out: &mut ViewOut,
) {
    let title = if vm.multi.title.is_empty() {
        "New Multi-Session".to_string()
    } else {
        vm.multi.title.clone()
    };
    let cwd = vm
        .cwd
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cli_providers = header_cli_providers(&vm.member_ids, members);
    let badge = |ui: &mut egui::Ui| header::header_badge(ui, "Multi");
    let mut renamed = None;
    let mut edit_team = None;
    header::header(
        ui,
        header::HeaderState {
            maximized,
            collapsed: vm.collapsed,
            focused: env.focused,
        },
        "Close multi-session",
        out,
        &badge,
        |ui| {
            session::status_dot(ui, agg_status);
            if !cwd.is_empty() {
                ui.label(RichText::new(cwd).small().color(theme::text_muted()))
                    .on_hover_text(vm.cwd.display().to_string());
            }
            for pid in &cli_providers {
                if let Some(tex) = conversation::cli_symbol(ui.ctx(), *pid) {
                    ui.add(
                        egui::Image::new(&tex)
                            .tint(conversation::symbol_tint(*pid))
                            .fit_to_exact_size(egui::vec2(14.0, 14.0)),
                    );
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                edit_team = team_controls(ui, vm, members, env);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    renamed = multi_title_label(ui, vm, &title);
                });
            });
        },
    );
    out.rename = renamed;
    out.edit_team = edit_team;
}

fn naming_id(multi_id: MultiSessionId) -> egui::Id {
    egui::Id::unique(("save_team_name", multi_id))
}

/// Longest team name the header badge shows whole.
const TEAM_BADGE_CHARS: usize = 24;

/// The header's saved-team controls: the team's menu, or Save team and its name field. Returns
/// the team to edit when asked.
fn team_controls(
    ui: &mut egui::Ui,
    vm: &mut MultiSessionVm,
    members: &HashMap<SessionId, SessionVm>,
    env: &Env,
) -> Option<TeamId> {
    if let Some(team) = &vm.saved_team {
        let mut edit = None;
        let mut name: String = team.name.chars().take(TEAM_BADGE_CHARS).collect();
        if name.len() < team.name.len() {
            name.push('\u{2026}');
        }
        ui.menu_button(
            RichText::new(icons::with(icons::MULTI, &name)).small(),
            |ui| {
                let roster = teams::live_roster(&vm.member_ids, members);
                ui.label(
                    RichText::new(teams::handle_list(&roster))
                        .small()
                        .color(theme::text_muted()),
                );
                if ui
                    .button("Edit team")
                    .on_hover_text("Members, instructions and memory")
                    .clicked()
                {
                    edit = Some(team.id);
                    ui.close();
                }
                if ui
                    .button("Update team")
                    .on_hover_text("Save these models and efforts to the team")
                    .clicked()
                {
                    let _ = env.cmd_tx.send(ManagerCmd::SaveTeam(SavedTeam {
                        id: team.id,
                        name: team.name.clone(),
                        members: roster.clone(),
                    }));
                    ui.close();
                }
                if ui
                    .button("Copy as new team")
                    .on_hover_text("These models, with this team's instructions and memory")
                    .clicked()
                {
                    let _ = env.cmd_tx.send(ManagerCmd::CopyTeam {
                        source_id: team.id,
                        members_override: Some(roster),
                    });
                    ui.close();
                }
            },
        );
        return edit;
    }
    let id = naming_id(vm.multi.id);
    let Some(name) = vm.naming_team.as_mut() else {
        let resp = ui
            .button(icons::with(icons::NEW_SESSION, icons::MULTI))
            .on_hover_text("Save team");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Save team"));
        if resp.clicked() {
            vm.begin_naming_team();
        }
        return None;
    };
    crate::widgets::selection_menu::mark_text_box(ui.ctx());
    let edit = ui.add(
        egui::TextEdit::singleline(name)
            .id(id)
            .hint_text("Team name")
            .desired_width(160.0),
    );
    // The field takes the keyboard as it appears.
    if std::mem::take(&mut vm.focus_team_name) {
        edit.request_focus();
        return None;
    }
    if !edit.lost_focus() {
        return None;
    }
    if ui.input(|i| i.key_pressed(Key::Enter)) && !name.trim().is_empty() {
        let team = SavedTeam {
            id: TeamId::new(),
            name: name.trim().to_string(),
            members: teams::live_roster(&vm.member_ids, members),
        };
        let team_id = team.id;
        let _ = env.cmd_tx.send(ManagerCmd::SaveTeam(team));
        let _ = env.cmd_tx.send(ManagerCmd::LinkMultiTeam {
            multi_id: vm.multi.id,
            team_id,
        });
    }
    vm.naming_team = None;
    None
}

fn multi_title_label(ui: &mut egui::Ui, vm: &mut MultiSessionVm, title: &str) -> Option<String> {
    let id = egui::Id::unique(("rename_multi_title", vm.multi.id));
    if let Some(buf) = vm.renaming.as_mut() {
        crate::widgets::selection_menu::mark_text_box(ui.ctx());
        ui.label(RichText::new("•").strong());
        let edit = ui.add(
            egui::TextEdit::singleline(buf)
                .id(id)
                .desired_width(f32::INFINITY),
        );
        if edit.lost_focus() {
            let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
            let text = vm.renaming.take().unwrap_or_default();
            return (!cancelled).then_some(text);
        }
        return None;
    }
    let resp = ui
        .add(
            egui::Label::new(RichText::new(format!("• {title}")).strong())
                .truncate()
                .sense(egui::Sense::click()),
        )
        .on_hover_cursor(egui::CursorIcon::Text)
        .on_hover_text("Click to rename");
    if resp.clicked() {
        let len = vm.multi.title.chars().count();
        vm.renaming = Some(vm.multi.title.clone());
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(len),
            )));
        state.store(ui.ctx(), id);
        ui.memory_mut(|m| m.request_focus(id));
    }
    None
}

/// Draws one clickable tab container whose selected/hover highlight wraps its entire contents
/// (`status dot + provider icon + handle`, or `Team`).
fn tab_item(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    selected: bool,
    body: impl FnOnce(&mut egui::Ui),
) -> bool {
    let mut prepared = egui::Frame::new()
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
    if !selected && resp.hovered() {
        prepared.frame.fill = theme::bg_hover();
    }
    prepared.paint(ui);
    if selected {
        let line = egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.bottom() - 2.0),
            rect.right_bottom(),
        );
        ui.painter().rect_filled(line, 0.0, theme::accent());
    }
    resp.clicked()
}

fn tab_bar(ui: &mut egui::Ui, vm: &mut MultiSessionVm, members: &HashMap<SessionId, SessionVm>) {
    egui::Frame::new()
        .fill(theme::bg_raised())
        .stroke(egui::Stroke::new(1.0, theme::border()))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if tab_item(
                    ui,
                    ("multi_tab_team", vm.multi.id),
                    vm.active_tab == MultiTab::Team,
                    |ui| {
                        ui.label(RichText::new("Team").strong());
                    },
                ) {
                    vm.active_tab = MultiTab::Team;
                }
                ui.separator();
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
                        session::status_dot(ui, &m.status);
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

fn member_subbar(ui: &mut egui::Ui, member: &mut SessionVm, env: &Env) {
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
        .stroke(egui::Stroke::new(1.0, theme::border()))
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(model_label).small().strong());
                ui.label(RichText::new("(locked)").small().color(theme::text_muted()));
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
                    .on_hover_text("Thinking");
                if effort != member.session.effort {
                    member.session.effort = effort;
                    let _ = env.cmd_tx.send(ManagerCmd::SetEffort {
                        session_id: member.session.id,
                        effort,
                    });
                }
                let on = member.session.auto_mode;
                let (auto_text, fill, fg, stroke) = if on {
                    (
                        icons::with(icons::AUTO, "Auto: ON"),
                        theme::ok_bg(),
                        theme::ok(),
                        theme::ok(),
                    )
                } else {
                    (
                        icons::with(icons::AUTO, "Auto: OFF"),
                        theme::bg_hover(),
                        theme::text(),
                        egui::Color32::TRANSPARENT,
                    )
                };
                let pill = egui::Button::new(RichText::new(auto_text).small().color(fg))
                    .fill(fill)
                    .stroke(egui::Stroke::new(1.0, stroke));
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
                    .add(header::stop_button(icons::with(icons::STOP, "Stop")).small())
                    .clicked()
                {
                    let _ = env.cmd_tx.send(ManagerCmd::Interrupt {
                        session_id: member.session.id,
                    });
                }
            });
        });
}

fn effort_name(e: Effort) -> &'static str {
    match e {
        Effort::Default => "Default",
        Effort::Low => "Low",
        Effort::Medium => "Medium",
        Effort::High => "High",
        Effort::XHigh => "X-High",
        Effort::Max => "Max",
    }
}

pub(crate) enum CombinedKind {
    User {
        target: Option<String>,
    },
    MemberReply {
        handle: String,
        provider: ProviderId,
    },
    Broadcast {
        sender_handle: String,
        sender_provider: ProviderId,
    },
}

pub(crate) struct CombinedEntry {
    pub(crate) id: uuid::Uuid,
    created_at: time::OffsetDateTime,
    kind_rank: u8,
    order_key: (usize, i64, usize),
    pub(crate) kind: CombinedKind,
    pub(crate) text: String,
}

/// The Team feed as last built, and what it was built from: the message count and last id of the
/// team and of each member, with the member's handle. Messages are only ever appended.
#[derive(Default)]
pub struct FeedCache {
    key: Vec<(usize, Option<uuid::Uuid>, Option<String>)>,
    entries: Arc<Vec<CombinedEntry>>,
}

impl FeedCache {
    pub fn invalidate(&mut self) {
        self.key.clear();
    }
}

/// Revision hash of everything that builds the Team feed, for `find::update` to detect changes.
pub(crate) fn feed_revision(vm: &MultiSessionVm, members: &HashMap<SessionId, SessionVm>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    vm.team_messages.len().hash(&mut h);
    vm.team_messages.last().map(|m| m.id).hash(&mut h);
    for sid in &vm.member_ids {
        if let Some(m) = members.get(sid) {
            m.messages.len().hash(&mut h);
            m.messages.last().map(|msg| msg.id).hash(&mut h);
        }
    }
    h.finish()
}

/// The Team feed, from the cache unless a message arrived since it was built.
pub(crate) fn combined_feed(
    vm: &mut MultiSessionVm,
    members: &HashMap<SessionId, SessionVm>,
) -> Arc<Vec<CombinedEntry>> {
    let team = (
        vm.team_messages.len(),
        vm.team_messages.last().map(|m| m.id),
        None,
    );
    let key: Vec<_> = std::iter::once(team)
        .chain(vm.member_ids.iter().map(|sid| {
            members.get(sid).map_or((0, None, None), |m| {
                let handle = m.session.agent_handle.clone();
                (m.messages.len(), m.messages.last().map(|m| m.id), handle)
            })
        }))
        .collect();
    if vm.feed.key != key {
        vm.feed.entries = Arc::new(collect_combined_feed(vm, members));
        vm.feed.key = key;
    }
    vm.feed.entries.clone()
}

fn collect_combined_feed(
    vm: &MultiSessionVm,
    members: &HashMap<SessionId, SessionVm>,
) -> Vec<CombinedEntry> {
    let mut entries = Vec::new();
    for tm in &vm.team_messages {
        let (kind_rank, kind) = match &tm.kind {
            TeamMessageKind::User { target } => (
                0,
                CombinedKind::User {
                    target: target.clone(),
                },
            ),
            TeamMessageKind::Broadcast {
                sender_handle,
                sender_provider,
            } => (
                2,
                CombinedKind::Broadcast {
                    sender_handle: sender_handle.clone(),
                    sender_provider: *sender_provider,
                },
            ),
        };
        entries.push(CombinedEntry {
            id: tm.id,
            created_at: tm.created_at,
            kind_rank,
            order_key: (0, tm.seq, 0),
            kind,
            text: tm.content_text.clone(),
        });
    }
    for (member_idx, sid) in vm.member_ids.iter().enumerate() {
        let Some(member) = members.get(sid) else {
            continue;
        };
        let handle = member
            .session
            .agent_handle
            .as_deref()
            .unwrap_or("agent")
            .to_string();
        let default_provider = member.session.provider_id;
        for msg in &member.messages {
            if msg.role != Role::Assistant {
                continue;
            }
            let provider = msg.provider_id.unwrap_or(default_provider);
            let segs = split_broadcast_segments(&msg.content_text);
            for (seg_idx, seg) in segs.into_iter().enumerate() {
                if let TextSegment::Plain(body) = seg {
                    if body.trim().is_empty() {
                        continue;
                    }
                    let id = conversation::segment_id(msg.id, seg_idx);
                    let label = msg
                        .sender_handle
                        .clone()
                        .unwrap_or_else(|| format!("#{handle}"));
                    entries.push(CombinedEntry {
                        id,
                        created_at: msg.created_at,
                        kind_rank: 1,
                        order_key: (member_idx, msg.seq, seg_idx),
                        kind: CombinedKind::MemberReply {
                            handle: label,
                            provider,
                        },
                        text: body,
                    });
                }
            }
        }
    }
    entries.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.kind_rank.cmp(&b.kind_rank))
            .then_with(|| a.order_key.cmp(&b.order_key))
    });
    entries
}

fn team_feed(
    ui: &mut egui::Ui,
    vm: &mut MultiSessionVm,
    members: &HashMap<SessionId, SessionVm>,
    handles: &[String],
    md_cache: &mut CommonMarkCache,
    media: &MediaCache,
) -> Option<PathBuf> {
    let entries = combined_feed(vm, members);
    let place = Place {
        workspace_id: vm.multi.workspace_id,
        cwd: vm.cwd.clone(),
        team: vm.saved_team.clone(),
    };
    let any_live = vm.member_ids.iter().any(|sid| {
        members.get(sid).is_some_and(|m| {
            !m.live_text.is_empty() || m.thinking_tokens.is_some() || m.status_text.is_some()
        })
    });
    let working_clis = working::clis(
        vm.member_ids
            .iter()
            .filter_map(|id| members.get(id))
            .map(|m| (m.session.provider_id, &m.status, m.live_text.as_str())),
    );
    let mut open_file = None;
    let find_mark = crate::workspace::find::mark(
        ui.ctx(),
        crate::workspace::WindowKind::MultiSession(vm.multi.id),
    );
    let jump = find_mark
        .as_ref()
        .is_some_and(|m| crate::workspace::find::take_jump(ui, m));
    let current = find_mark
        .as_ref()
        .and_then(|m| m.matches.get(m.current).copied());
    let feed_id = ("team_feed", vm.multi.id);
    let nav_id = ui.make_persistent_id(feed_id);
    let nav = scroll_nav::take(ui.ctx(), nav_id);
    let out = nav.area(feed_id).show_viewport(ui, |ui, viewport| {
        theme::chat_text(ui);
            let content_top = ui.cursor().min;
            egui::Frame::new()
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let width = ui.available_width();
                    let mut rows = vm.row_heights.begin(ui, content_top.y, viewport);
                    if entries.is_empty() && !any_live {
                        let roster = handles
                            .iter()
                            .map(|h| format!("#{h}"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.label(
                            RichText::new(format!(
                                "Team ready ({roster}). Send a prompt to everyone, or address one model with #handle: message."
                            ))
                            .color(theme::text_muted()),
                        );
                    }
                    for (i, entry) in entries.iter().enumerate() {
                        let lines = entry.text.len() as f32 / (width / 8.0).max(20.0);
                        let spec = RowSpec {
                            key: scroll_list::key(entry.id),
                            estimate: (52.0 + lines * 18.0).clamp(60.0, 616.0),
                            force: current == Some(i),
                        };
                        let shapes_before = crate::workspace::find::next_shape(ui);
                        let mut unsearched = Vec::new();
                        let drawn = rows.row(ui, spec, |ui| {
                            let mut view = RichView {
                                md_cache: &mut *md_cache,
                                links: &mut vm.path_links,
                                blocks: &mut vm.rich_blocks,
                                media,
                                cwd: &vm.cwd,
                                unsearched: find_mark.is_some().then_some(&mut unsearched),
                            };
                            let drawn = ui.scope(|ui| {
                                let chat = (&place, vm.multi.id);
                                combined_entry_row(ui, &mut view, chat, entry, shapes_before)
                            });
                            if open_file.is_none() {
                                open_file = drawn.inner;
                            }
                            drawn.response.rect
                        });
                        if let (Some(mark), Some(rect)) = (&find_mark, drawn) {
                            if current == Some(i) {
                                ui.painter().rect_filled(
                                    rect.expand(3.0),
                                    0.0,
                                    theme::find_block(),
                                );
                                let nth = mark.current - mark.matches.partition_point(|&x| x < i);
                                crate::workspace::find::paint_message_words(
                                    ui,
                                    shapes_before,
                                    &unsearched,
                                    &mark.query,
                                    nth,
                                );
                                if jump {
                                    ui.scroll_to_rect(rect, Some(egui::Align::Center));
                                }
                            }
                        }
                        ui.add_space(8.0);
                    }
                    // Show live streaming output or thinking state for busy members at the bottom.
                    for sid in &vm.member_ids {
                        let Some(member) = members.get(sid) else {
                            continue;
                        };
                        if member.live_text.is_empty()
                            && member.thinking_tokens.is_none()
                            && member.status_text.is_none()
                        {
                            continue;
                        }
                        let handle = member.session.agent_handle.as_deref().unwrap_or("agent");
                        let provider = member.session.provider_id;
                        ui.horizontal_top(|ui| {
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(20.0, 20.0),
                                egui::Sense::hover(),
                            );
                            if let Some(tex) = conversation::cli_symbol(ui.ctx(), provider) {
                                egui::Image::new(&tex)
                                    .tint(conversation::symbol_tint(provider))
                                    .paint_at(ui, rect);
                            }
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("#{handle}"))
                                            .small()
                                            .strong()
                                            .color(theme::text()),
                                    );
                                    ui.label(
                                        RichText::new("responding…")
                                            .small()
                                            .color(theme::text_muted()),
                                    );
                                });
                                if !member.live_text.is_empty() {
                                    let mut view = RichView {
                                        md_cache: &mut *md_cache,
                                        links: &mut vm.path_links,
                                        blocks: &mut vm.rich_blocks,
                                        media,
                                        cwd: &vm.cwd,
                                        unsearched: None,
                                    };
                                    view.live(ui, ("team_live", sid.0), &member.live_text);
                                } else if let Some(text) = member.status_text.clone().or_else(|| {
                                    member
                                        .thinking_tokens
                                        .map(|n| format!("Thinking… ~{n} tokens"))
                                }) {
                                    ui.horizontal(|ui| {
                                        crate::widgets::spinner(ui, 12.0);
                                        ui.label(RichText::new(text).color(theme::text_muted()));
                                    });
                                }
                            });
                        });
                        ui.add_space(8.0);
                    }
                    working::show(ui, &working_clis);
                    rows.end(ui, jump || nav.top || nav.bottom || vm.scroll_to_end);
                });
            nav.jump_top(ui, content_top);
            if std::mem::take(&mut vm.scroll_to_end) || nav.bottom {
                ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
            }
        });
    vm.row_heights.after(&out);
    scroll_nav::show(ui, &out, nav_id);
    open_file
}

fn combined_entry_row(
    ui: &mut egui::Ui,
    view: &mut RichView<'_>,
    (place, multi_id): (&Place, MultiSessionId),
    entry: &CombinedEntry,
    shapes_before: usize,
) -> Option<PathBuf> {
    let skip_header = |ui: &egui::Ui, view: &mut RichView<'_>| {
        if let Some(skip) = view.unsearched.as_deref_mut() {
            skip.push(shapes_before..crate::workspace::find::next_shape(ui));
        }
    };
    conversation::with_time(ui, entry.created_at, |ui| match &entry.kind {
        CombinedKind::User { target } => conversation::bubble(
            ui,
            conversation::Tail::Right,
            theme::bg_raised(),
            theme::border_light(),
            |ui| {
                let to = target
                    .as_deref()
                    .map_or_else(|| "To: All".to_string(), |h| format!("To: #{h}"));
                ui.label(RichText::new(to).small().strong().color(theme::accent()));
                skip_header(ui, view);
                view.links
                    .markdown(ui, view.md_cache, view.cwd, entry.id, &entry.text)
            },
        ),
        CombinedKind::MemberReply { handle, provider } => {
            ui.horizontal_top(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                if let Some(tex) = conversation::cli_symbol(ui.ctx(), *provider) {
                    egui::Image::new(&tex)
                        .tint(conversation::symbol_tint(*provider))
                        .paint_at(ui, rect);
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(handle).small().strong().color(theme::text()));
                    skip_header(ui, view);
                    let chat = Chat {
                        place,
                        session_id: None,
                        multi_id: Some(multi_id),
                    };
                    card::message(ui, view, &chat, entry.id, &entry.text)
                })
                .inner
            })
            .inner
        }
        CombinedKind::Broadcast {
            sender_handle,
            sender_provider,
        } => {
            // Subtle bluish bubble on the left, so model-to-model messages stand out from the
            // user's (right) while blending with the window background.
            conversation::bubble(
                ui,
                conversation::Tail::Left,
                theme::broadcast_bg(),
                theme::broadcast_border(),
                |ui| {
                    ui.horizontal(|ui| {
                        if let Some(tex) = conversation::cli_symbol(ui.ctx(), *sender_provider) {
                            ui.add(
                                egui::Image::new(&tex)
                                    .tint(conversation::symbol_tint(*sender_provider))
                                    .fit_to_exact_size(egui::vec2(14.0, 14.0)),
                            );
                        }
                        ui.label(
                            RichText::new(format!("#{sender_handle} \u{2192} Team"))
                                .small()
                                .strong()
                                .color(theme::text()),
                        );
                        egui::Frame::new()
                            .fill(theme::bg_app())
                            .stroke(egui::Stroke::new(1.0, theme::broadcast_border()))
                            .corner_radius(crate::windows::header::BADGE_RADIUS)
                            .inner_margin(egui::Margin::symmetric(5, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("Model-to-model")
                                        .small()
                                        .color(theme::text_muted()),
                                );
                            });
                    });
                    ui.add_space(4.0);
                    skip_header(ui, view);
                    view.message(ui, entry.id, &entry.text)
                },
            )
        }
    })
}

fn unified_composer(
    ui: &mut egui::Ui,
    vm: &mut MultiSessionVm,
    handles: &[String],
    members: &mut HashMap<SessionId, SessionVm>,
    any_busy: bool,
    env: &Env,
    out: &mut ViewOut,
) {
    let (parsed_target, _) = parse_user_target(&vm.input, handles);
    let edit_id = egui::Id::unique(("multi_input", vm.multi.id));
    let input_focused = ui.memory(|m| m.has_focus(edit_id));

    // Only suppress the Copy/Quote popup when this text box actually has focus.
    if input_focused {
        crate::widgets::selection_menu::mark_text_box(ui.ctx());
        if let Some(files) =
            ui.input_mut(|i| composer::take_pasted_files(&mut i.events, composer::clipboard_files))
        {
            if let Some(msg) = composer::append_mentions(&mut vm.input, &vm.cwd, &files) {
                vm.attach_note = Some((msg, std::time::Instant::now()));
            }
        }
        out.pasted_image = ui.input_mut(|i| composer::take_pasted_image(&mut i.events));
    }

    // Check status of the *targeted* member(s) specifically.
    let mut target_busy = false;
    let mut target_alive = false;
    for &sid in &vm.member_ids {
        let Some(m) = members.get(&sid) else {
            continue;
        };
        let matches = parsed_target
            .as_deref()
            .is_none_or(|t| m.session.agent_handle.as_deref() == Some(t));
        if !matches {
            continue;
        }
        match &m.status {
            SessionStatus::Idle => target_alive = true,
            SessionStatus::Starting | SessionStatus::Streaming | SessionStatus::NeedsApproval => {
                target_alive = true;
                target_busy = true;
            }
            SessionStatus::Error(_) | SessionStatus::Closed => {}
        }
    }

    // `#` handle autocomplete popup: keep visible while pointer is over the popup so clicks land
    // before focus leaves `edit_id`; keyboard navigation stays strictly gated on `input_focused`.
    let completion_matches = if vm.handle_popup_dismissed {
        Vec::new()
    } else {
        handle_completions(&vm.input, handles)
    };
    let on_popup = vm
        .handle_popup_rect
        .is_some_and(|r| ui.input(|i| i.pointer.latest_pos().is_some_and(|p| r.contains(p))));
    if !completion_matches.is_empty() && (input_focused || on_popup) {
        vm.handle_popup_sel = vm
            .handle_popup_sel
            .min(completion_matches.len().saturating_sub(1));
        let (up, down, pick, esc) = if input_focused {
            ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    i.consume_key(Modifiers::NONE, Key::Tab)
                        || i.consume_key(Modifiers::NONE, Key::Enter),
                    i.consume_key(Modifiers::NONE, Key::Escape),
                )
            })
        } else {
            (false, false, false, false)
        };
        if esc {
            vm.handle_popup_dismissed = true;
            vm.handle_popup_rect = None;
        } else if pick {
            let chosen = completion_matches[vm.handle_popup_sel].clone();
            vm.input = format!("#{chosen}: ");
            vm.focus_input = true;
            vm.handle_popup_rect = None;
        } else {
            if up {
                vm.handle_popup_sel = vm.handle_popup_sel.saturating_sub(1);
            }
            if down {
                vm.handle_popup_sel = (vm.handle_popup_sel + 1).min(completion_matches.len() - 1);
            }
            let mut picked_click = false;
            let frame_resp = egui::Frame::new()
                .fill(theme::bg_raised())
                .stroke(egui::Stroke::new(1.0, theme::border_strong()))
                .inner_margin(egui::Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (idx, h) in completion_matches.iter().enumerate() {
                            if ui
                                .selectable_label(idx == vm.handle_popup_sel, format!("#{h}"))
                                .clicked()
                            {
                                vm.input = format!("#{h}: ");
                                vm.focus_input = true;
                                picked_click = true;
                            }
                        }
                    });
                });
            vm.handle_popup_rect = (!picked_click).then_some(frame_resp.response.rect);
            ui.add_space(4.0);
        }
    } else {
        vm.handle_popup_rect = None;
    }

    let mention_popup = composer::mention_popup_start_for(
        ui,
        &mut vm.input,
        &mut vm.mention,
        edit_id,
        input_focused,
        &mut out.index_files,
    );
    let pressed = if input_focused {
        ui.input_mut(|i| keymap::take_send(i, env.send_on_enter))
    } else {
        None
    };
    let hotkey_other = pressed == Some(Action::SendOther);
    let mut do_send = pressed.is_some();
    let mut steer = match env.send_mode {
        SendMode::Steer => !hotkey_other,
        SendMode::Queue => hotkey_other,
    };

    if std::mem::take(&mut vm.focus_input) {
        let ctx = ui.ctx();
        let mut state = egui::TextEdit::load_state(ctx, edit_id).unwrap_or_default();
        let end = egui::text::CCursor::new(vm.input.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ctx, edit_id);
        ctx.memory_mut(|m| m.request_focus(edit_id));
    }

    let break_all = env.break_all;
    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
        let mut job = egui::text::LayoutJob::simple(
            buf.as_str().to_owned(),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
            wrap,
        );
        job.wrap.break_anywhere = break_all;
        ui.fonts_mut(|f| f.layout_job(job))
    };

    let hint = if target_busy {
        format!(
            "Message all models or #handle: ({})",
            keymap::running_send_hint(env.send_on_enter, env.send_mode)
        )
    } else {
        format!(
            "Message all models or #handle: ({} to send)",
            keymap::send_hint_key(env.send_on_enter)
        )
    };
    let has_body = !parse_user_target(&vm.input, handles).1.is_empty();
    let can_send = has_body && target_alive;

    // Input box matching standalone `composer.rs`: same min/max rows, frame, and right-aligned
    // 48x48 Send button + Stop All button.
    let stop_label = any_busy.then(|| icons::with(icons::STOP, "Stop All"));
    composer::show_attach_note(ui, &mut vm.attach_note);
    card::notice(ui, WindowKind::MultiSession(vm.multi.id));
    let input_box = header::message_box().show(ui, |ui| {
        ui.horizontal_top(|ui| {
            let w = composer::input_width(ui, stop_label.as_deref());
            let max_h = INPUT_MAX_ROWS as f32 * ui.text_style_height(&egui::TextStyle::Body);
            let input_h = ui
                .allocate_ui(egui::vec2(w, max_h), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("multi_input_scroll", vm.multi.id))
                        .max_height(max_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if ui
                                .add(
                                    egui::TextEdit::multiline(&mut vm.input)
                                        .id(edit_id)
                                        .frame(egui::Frame::NONE)
                                        .desired_width(f32::INFINITY)
                                        .desired_rows(INPUT_MIN_ROWS)
                                        .layouter(&mut layouter)
                                        .hint_text(hint),
                                )
                                .changed()
                            {
                                vm.handle_popup_dismissed = false;
                            }
                        });
                })
                .response
                .rect
                .height();
            composer::side_buttons(ui, input_h, |ui| {
                if let Some(label) = stop_label.clone() {
                    let stop =
                        header::stop_button(label).min_size(egui::vec2(0.0, composer::BUTTON_SIZE));
                    if ui
                        .add(stop)
                        .on_hover_text("Stop all running models and clear queued broadcasts")
                        .clicked()
                    {
                        let _ = env.cmd_tx.send(ManagerCmd::InterruptMultiAll {
                            multi_id: vm.multi.id,
                        });
                    }
                }
                let btn = header::primary_button(RichText::new(icons::SEND).size(26.0))
                    .min_size(egui::vec2(composer::BUTTON_SIZE, composer::BUTTON_SIZE));
                let mut resp =
                    ui.add_enabled(can_send, btn)
                        .on_disabled_hover_text(if !target_alive {
                            "Target model is not running"
                        } else {
                            "Type a message to send"
                        });
                if target_busy {
                    let other = keymap::send_other_hint_key(env.send_on_enter);
                    resp = resp.on_hover_text(match env.send_mode {
                        SendMode::Queue => {
                            format!("Queue: sent when the turn ends ({other} to steer)")
                        }
                        SendMode::Steer => {
                            format!("Steer: sent into the running turn ({other} to queue)")
                        }
                    });
                }
                if resp.clicked() {
                    do_send = true;
                    steer = env.send_mode == SendMode::Steer;
                }
            });
        });
    });
    composer::mention_popup_show_for(
        ui,
        egui::Id::unique(("multi_mention_popup", vm.multi.id)),
        &mut vm.input,
        &mut vm.mention,
        edit_id,
        input_box.response.rect,
        mention_popup,
    );

    // Quick target pills sit directly under the input box (same row position as standalone
    // composer controls). A member tab adds that session's stats; the Team tab has none.
    let tab_usage = match vm.active_tab {
        MultiTab::Team => None,
        MultiTab::Member(sid) => members.get(&sid).map(|m| {
            (
                &m.session.usage,
                matches!(m.status, SessionStatus::Starting | SessionStatus::Streaming),
            )
        }),
    };
    let box_width = input_box.response.rect.width();
    ui.add_space(4.0);
    composer::controls_row(ui, box_width, |ui| {
        ui.horizontal_wrapped(|ui| {
            if composer::attach_button(ui) {
                out.attach = true;
            }
            ui.label(RichText::new("To:").small().color(theme::text_muted()));
            let is_all = parsed_target.is_none();
            if ui
                .selectable_label(is_all, RichText::new("All").small())
                .clicked()
            {
                strip_target_prefix(&mut vm.input, handles);
                vm.handle_popup_dismissed = false;
                vm.focus_input = true;
            }
            for h in handles {
                let sel = parsed_target.as_deref() == Some(h.as_str());
                if ui
                    .selectable_label(sel, RichText::new(format!("#{h}")).small())
                    .clicked()
                {
                    set_target_prefix(&mut vm.input, handles, h);
                    vm.handle_popup_dismissed = false;
                    vm.focus_input = true;
                }
            }
            if target_busy {
                let other = keymap::send_other_hint_key(env.send_on_enter);
                let (alt_label, alt_steer, alt_tip) = match env.send_mode {
                    SendMode::Queue => (
                        "Steer",
                        true,
                        format!("Send immediately into running turn ({other})"),
                    ),
                    SendMode::Steer => (
                        "Queue",
                        false,
                        format!("Queue until running turn finishes ({other})"),
                    ),
                };
                if ui
                    .add_enabled(
                        can_send,
                        egui::Button::new(RichText::new(alt_label).small()),
                    )
                    .on_hover_text(alt_tip)
                    .clicked()
                {
                    do_send = true;
                    steer = alt_steer;
                }
            }
            if let Some((usage, working)) = tab_usage {
                composer::session_stats(ui, usage, working);
            }
        });
    });

    if do_send && target_alive {
        let (target, body) = parse_user_target(&vm.input, handles);
        if !body.is_empty() {
            // `/remember` and `/forget` are Xade's own: nothing is sent to the team.
            let command = memory::is_command(ui.ctx(), body);
            if let (false, Some(memory)) = (command, SharedMemory::active(ui.ctx())) {
                let window = WindowKind::MultiSession(vm.multi.id);
                memory.lock().clear_notice(window);
            }
            let text = std::mem::take(&mut vm.input);
            vm.attach_note = None;
            vm.handle_popup_dismissed = false;
            // Team feed scrolls when `MultiTeamMessage` arrives; if the user is on a targeted
            // member tab whose turn is queued, scroll it now too instead of waiting for drain.
            if let MultiTab::Member(sid) = vm.active_tab {
                if let Some(member) = members.get_mut(&sid).filter(|_| !command) {
                    let targeted = target
                        .as_deref()
                        .is_none_or(|t| member.session.agent_handle.as_deref() == Some(t));
                    if targeted {
                        member.scroll_to_end = true;
                    }
                }
            }
            let _ = env.cmd_tx.send(ManagerCmd::SendMulti {
                multi_id: vm.multi.id,
                text,
                steer,
                context: env.ide_context.map(str::to_string),
            });
        }
    }
}

fn handle_completions(input: &str, handles: &[String]) -> Vec<String> {
    let trimmed = input.trim_start();
    let Some(rest) = trimmed.strip_prefix('#') else {
        return Vec::new();
    };
    if rest.contains(':') || rest.contains(char::is_whitespace) {
        return Vec::new();
    }
    let q = rest.to_ascii_lowercase();
    handles
        .iter()
        .filter(|h| h.to_ascii_lowercase().starts_with(&q))
        .cloned()
        .collect()
}

fn strip_target_prefix(input: &mut String, handles: &[String]) {
    let (target, body) = parse_user_target(input, handles);
    if target.is_some() {
        *input = body.to_string();
    }
}

fn set_target_prefix(input: &mut String, handles: &[String], handle: &str) {
    let (_, body) = parse_user_target(input, handles);
    let body = body.to_string();
    if body.is_empty() {
        *input = format!("#{handle}: ");
    } else {
        *input = format!("#{handle}: {body}");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn handle_completion_and_target_prefix_helpers() {
        let handles = vec!["opus-1".into(), "sonnet-1".into(), "neon-1".into()];
        assert_eq!(handle_completions("#", &handles), handles);
        assert_eq!(handle_completions("#so", &handles), ["sonnet-1"]);
        assert!(handle_completions("#opus-1: hi", &handles).is_empty());
        assert!(handle_completions("hello", &handles).is_empty());

        let mut input = "plan feature x".to_string();
        set_target_prefix(&mut input, &handles, "opus-1");
        assert_eq!(input, "#opus-1: plan feature x");
        set_target_prefix(&mut input, &handles, "neon-1");
        assert_eq!(input, "#neon-1: plan feature x");
        strip_target_prefix(&mut input, &handles);
        assert_eq!(input, "plan feature x");
    }

    /// Every text painted by the window on `tab`, with where it landed.
    fn painted(tab: MultiTab, member: SessionVm) -> Vec<(String, egui::Rect)> {
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let env = Env {
            cmd_tx: &tx,
            providers: &[],
            fork_targets: &[],
            vscode: None,
            maximized: None,
            send_mode: SendMode::Queue,
            send_on_enter: false,
            break_all: true,
            ide_context: None,
            focused: false,
            media: &Default::default(),
        };
        let sid = member.session.id;
        let now = member.session.created_at;
        let multi = MultiSession {
            id: xade_core::MultiSessionId::new(),
            workspace_id: member.session.workspace_id,
            title: "t".into(),
            preview_snippet: String::new(),
            created_at: now,
            updated_at: now,
            team_id: None,
        };
        let mut vm = MultiSessionVm::new(multi, "/tmp".into(), vec![sid], Vec::new());
        if tab != MultiTab::Team {
            vm.active_tab = MultiTab::Member(sid);
        }
        let mut members = HashMap::from([(sid, member)]);
        let mut cache = CommonMarkCache::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(700.0, 600.0),
            )),
            ..Default::default()
        };
        for _ in 0..2 {
            ctx.run_ui(input(), |ui| {
                show(ui, &mut vm, &mut members, &mut cache, &env, false);
            })
            .drop_without_applying_deltas();
        }
        let mut out = ctx.run_ui(input(), |ui| {
            show(ui, &mut vm, &mut members, &mut cache, &env, false);
        });
        out.textures_delta.clear();
        fn walk(s: &egui::Shape, t: &mut Vec<(String, egui::Rect)>) {
            match s {
                egui::Shape::Text(x) => {
                    t.push((x.galley.text().to_string(), s.visual_bounding_rect()))
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, t)),
                _ => {}
            }
        }
        let mut texts = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        texts
    }

    #[test]
    fn only_a_member_tab_shows_usage_and_the_expired_cache_note() {
        let member = || {
            let mut m = crate::chat::composer::test_support::vm(String::new());
            m.session.agent_handle = Some("opus-1".into());
            m.session.updated_at -= time::Duration::hours(2);
            m.session.usage.context_tokens_used = 42_000;
            m.session.usage.input_tokens = 1_200;
            m
        };
        let find = |texts: &[(String, egui::Rect)], s: &str| {
            texts.iter().find(|(t, _)| t.contains(s)).map(|(_, r)| *r)
        };

        let texts = painted(MultiTab::Member(SessionId::new()), member());
        assert!(find(&texts, "Cache expired").is_some(), "{texts:?}");
        let stats = find(&texts, "in 1.2k").unwrap();
        let to = find(&texts, "To:").unwrap();
        assert!(
            stats.y_range().intersects(to.y_range()) && stats.left() > to.right(),
            "stats sit right of the target pills: {stats:?} {to:?}"
        );

        let texts = painted(MultiTab::Team, member());
        assert!(find(&texts, "Cache expired").is_none(), "{texts:?}");
        assert!(find(&texts, "in 1.2k").is_none(), "{texts:?}");
    }

    #[test]
    fn team_feed_autoscrolls_after_send_for_all_and_individual_targets() {
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let env = Env {
            cmd_tx: &tx,
            providers: &[],
            fork_targets: &[],
            vscode: None,
            maximized: None,
            send_mode: SendMode::Queue,
            send_on_enter: true,
            break_all: true,
            ide_context: None,
            focused: true,
            media: &Default::default(),
        };
        let mut opus = crate::chat::composer::test_support::vm(String::new());
        opus.session.agent_handle = Some("opus-1".into());
        let mut sonnet = crate::chat::composer::test_support::vm(String::new());
        sonnet.session.agent_handle = Some("sonnet-1".into());
        let opus_id = opus.session.id;
        let sonnet_id = sonnet.session.id;
        let now = opus.session.created_at;
        let multi_id = xade_core::MultiSessionId::new();
        let multi = MultiSession {
            id: multi_id,
            workspace_id: opus.session.workspace_id,
            title: "t".into(),
            preview_snippet: String::new(),
            created_at: now,
            updated_at: now,
            team_id: None,
        };
        let team_msg = |seq: i64, kind: TeamMessageKind, text: &str| TeamMessage {
            id: uuid::Uuid::new_v4(),
            multi_session_id: multi_id,
            seq,
            kind,
            content_text: text.into(),
            created_at: now + time::Duration::seconds(seq),
        };
        let initial: Vec<_> = (0..30)
            .map(|i| {
                team_msg(
                    i,
                    TeamMessageKind::User { target: None },
                    &format!("filler team prompt {i}"),
                )
            })
            .collect();
        let mut vm = MultiSessionVm::new(multi, "/tmp".into(), vec![opus_id, sonnet_id], initial);
        let mut members = HashMap::from([(opus_id, opus), (sonnet_id, sonnet)]);
        let mut cache = CommonMarkCache::default();

        let mut frame = 0u64;
        let mut step = |vm: &mut MultiSessionVm,
                        members: &mut HashMap<SessionId, SessionVm>,
                        events: Vec<egui::Event>,
                        needle: &str|
         -> Option<f32> {
            fn find(s: &egui::Shape, needle: &str) -> Option<f32> {
                match s {
                    egui::Shape::Text(t) if t.galley.text().contains(needle) => Some(t.pos.y),
                    egui::Shape::Vec(v) => v.iter().find_map(|c| find(c, needle)),
                    _ => None,
                }
            }
            frame += 1;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700.0, 400.0),
                )),
                events,
                time: Some(frame as f64 * 0.016),
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| {
                show(ui, vm, members, &mut cache, &env, false);
            });
            let found = out.shapes.iter().find_map(|c| find(&c.shape, needle));
            out.drop_without_applying_deltas();
            found
        };
        let visible = |y: Option<f32>| y.is_some_and(|y| (0.0..400.0).contains(&y));

        // Settle at the bottom.
        for _ in 0..3 {
            step(&mut vm, &mut members, vec![], "filler team prompt 29");
        }
        assert!(visible(step(
            &mut vm,
            &mut members,
            vec![],
            "filler team prompt 29"
        )));

        // 1. Send to All while already at the bottom: MultiTeamMessage arrives on the next frame,
        //    followed 16ms later by live streaming text.
        vm.team_messages.push(team_msg(
            30,
            TeamMessageKind::User { target: None },
            "zzall_prompt",
        ));
        vm.scroll_to_end = true;
        step(&mut vm, &mut members, vec![], "zzall_prompt");
        assert!(
            visible(step(&mut vm, &mut members, vec![], "zzall_prompt")),
            "To: All prompt is visible at bottom"
        );
        members.get_mut(&opus_id).unwrap().live_text = (0..12)
            .map(|i| format!("opus live line {i}"))
            .chain(std::iter::once("zzall_stream_end".to_string()))
            .collect::<Vec<_>>()
            .join("\n\n");
        step(&mut vm, &mut members, vec![], "zzall_stream_end");
        assert!(
            visible(step(&mut vm, &mut members, vec![], "zzall_stream_end")),
            "streaming output after To: All send stays stuck to bottom"
        );
        members.get_mut(&opus_id).unwrap().live_text.clear();

        // 2. Scroll up: a model-to-model broadcast must NOT pull the reader down.
        let wheel = vec![
            egui::Event::PointerMoved(egui::pos2(300.0, 150.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                source: egui::MouseWheelSource::Wheel,
                delta: egui::vec2(0.0, 5000.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        step(&mut vm, &mut members, wheel, "zzall_prompt");
        // Let egui's wheel smoother finish before the broadcast and next send.
        for _ in 0..30 {
            step(&mut vm, &mut members, vec![], "zzall_prompt");
        }
        assert!(!visible(step(
            &mut vm,
            &mut members,
            vec![],
            "zzall_prompt"
        )));
        vm.team_messages.push(team_msg(
            31,
            TeamMessageKind::Broadcast {
                sender_handle: "opus-1".into(),
                sender_provider: ProviderId::Claude,
            },
            "zzbroadcast_ignore",
        ));
        step(&mut vm, &mut members, vec![], "zzbroadcast_ignore");
        assert!(
            !visible(step(&mut vm, &mut members, vec![], "zzbroadcast_ignore")),
            "broadcast must not pull a scrolled-up reader down"
        );

        // 3. Individual `#opus-1:` prompt while scrolled up jumps to the bottom and re-arms
        //    `stick_to_bottom` for the reply arriving 16ms later.
        vm.team_messages.push(team_msg(
            32,
            TeamMessageKind::User {
                target: Some("opus-1".into()),
            },
            "zzindiv_prompt",
        ));
        vm.scroll_to_end = true;
        step(&mut vm, &mut members, vec![], "zzindiv_prompt");
        assert!(
            visible(step(&mut vm, &mut members, vec![], "zzindiv_prompt")),
            "individual #handle prompt jumps to bottom"
        );
        members
            .get_mut(&opus_id)
            .unwrap()
            .messages
            .push(xade_core::Message {
                id: uuid::Uuid::new_v4(),
                session_id: opus_id,
                seq: 1,
                role: Role::Assistant,
                content_text: "zzindiv_reply".into(),
                thinking_text: None,
                tool_name: None,
                tool_use_id: None,
                tool_payload_json: None,
                is_error: false,
                provider_id: Some(ProviderId::Claude),
                sender_handle: None,
                created_at: now + time::Duration::seconds(33),
            });
        step(&mut vm, &mut members, vec![], "zzindiv_reply");
        assert!(
            visible(step(&mut vm, &mut members, vec![], "zzindiv_reply")),
            "reply to individual prompt stays stuck to bottom"
        );
    }

    #[test]
    fn the_team_feed_is_rebuilt_only_when_a_message_arrives() {
        let mut member = crate::chat::composer::test_support::vm(String::new());
        member.session.agent_handle = Some("opus-1".into());
        let sid = member.session.id;
        let now = member.session.created_at;
        let multi = MultiSession {
            id: xade_core::MultiSessionId::new(),
            workspace_id: member.session.workspace_id,
            title: "t".into(),
            preview_snippet: String::new(),
            created_at: now,
            updated_at: now,
            team_id: None,
        };
        let team_msg = |text: &str| TeamMessage {
            id: uuid::Uuid::new_v4(),
            multi_session_id: multi.id,
            seq: 0,
            kind: TeamMessageKind::User { target: None },
            content_text: text.into(),
            created_at: now,
        };
        let first = team_msg("hello team");
        let mut vm = MultiSessionVm::new(multi.clone(), "/tmp".into(), vec![sid], vec![first]);
        let mut members = HashMap::from([(sid, member)]);

        let a = combined_feed(&mut vm, &members);
        let b = combined_feed(&mut vm, &members);
        assert!(Arc::ptr_eq(&a, &b), "unchanged: reused");
        assert_eq!(a.len(), 1);

        vm.team_messages.push(team_msg("again"));
        let c = combined_feed(&mut vm, &members);
        assert!(
            !Arc::ptr_eq(&b, &c) && c.len() == 2,
            "a team message rebuilds it"
        );

        let m = members.get_mut(&sid).unwrap();
        let reply = crate::app::new_message(m, Role::Assistant, "a reply".into(), None);
        m.messages.push(reply);
        let d = combined_feed(&mut vm, &members);
        assert!(
            !Arc::ptr_eq(&c, &d) && d.len() == 3,
            "a member's reply rebuilds it"
        );
    }

    /// Frame cost of a Team feed of 3 members × 150 messages with broadcasts; see `crate::bench`.
    #[test]
    #[ignore = "measurement, run on --release"]
    fn bench_team_feed_3_members_150_messages() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let media = Default::default();
        let env = Env {
            cmd_tx: &tx,
            providers: &[],
            fork_targets: &[],
            vscode: None,
            maximized: None,
            send_mode: SendMode::Queue,
            send_on_enter: false,
            break_all: true,
            ide_context: None,
            focused: false,
            media: &media,
        };
        let mut members = HashMap::new();
        let mut ids = Vec::new();
        for handle in ["opus-1", "sonnet-1", "neon-1"] {
            let mut m = crate::chat::composer::test_support::vm(String::new());
            m.session.agent_handle = Some(handle.into());
            let (sid, now) = (m.session.id, m.session.created_at);
            for i in 0..150_usize {
                let text = if i % 3 == 0 {
                    format!(
                        "{}\n\n<broadcast>\nupdate {i} from #{handle}\n</broadcast>",
                        crate::bench::reply(i)
                    )
                } else {
                    crate::bench::reply(i)
                };
                m.messages.push(xade_core::Message {
                    id: uuid::Uuid::new_v4(),
                    session_id: sid,
                    seq: i as i64,
                    role: Role::Assistant,
                    content_text: text,
                    thinking_text: None,
                    tool_name: None,
                    tool_use_id: None,
                    tool_payload_json: None,
                    is_error: false,
                    provider_id: Some(ProviderId::Claude),
                    sender_handle: None,
                    created_at: now + time::Duration::seconds(i as i64),
                });
            }
            ids.push(sid);
            members.insert(sid, m);
        }
        let now = time::OffsetDateTime::now_utc();
        let multi_id = xade_core::MultiSessionId::new();
        let multi = MultiSession {
            id: multi_id,
            workspace_id: members[&ids[0]].session.workspace_id,
            title: "t".into(),
            preview_snippet: String::new(),
            created_at: now,
            updated_at: now,
            team_id: None,
        };
        let team: Vec<_> = (0..50)
            .map(|i| TeamMessage {
                id: uuid::Uuid::new_v4(),
                multi_session_id: multi_id,
                seq: i,
                kind: TeamMessageKind::User { target: None },
                content_text: format!("team prompt {i}"),
                created_at: now + time::Duration::seconds(i * 3),
            })
            .collect();
        let mut vm = MultiSessionVm::new(multi, "/tmp".into(), ids, team);
        let mut cache = CommonMarkCache::default();
        crate::bench::frames("team feed 3x150", egui::vec2(700.0, 900.0), |ui| {
            show(ui, &mut vm, &mut members, &mut cache, &env, false);
        });
    }
}
