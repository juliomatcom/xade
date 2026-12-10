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
use crate::settings::config::SendMode;
use crate::settings::keymap::{self, Action};
use crate::settings::theme;
use crate::ui::controls;
use crate::ui::icons;
use crate::ui::scroll_list::{self, RowSpec};
use crate::ui::scroll_nav;
use crate::ui::working;
use crate::windows::header;
use crate::windows::session::{self, ViewOut};
use crate::workspace::{Env, WindowKind};

mod feed;
mod input;
pub mod modal;
mod tabs;
#[cfg(test)]
mod tests;
mod toolbar;

pub use feed::*;
use input::*;
use tabs::*;
use toolbar::*;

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
    /// Pasted images still being saved; the composer shows a skeleton and holds Send.
    pub attaching: usize,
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
    pub row_heights: crate::ui::scroll_list::VirtualHeights,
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
            attaching: 0,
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
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(theme::bg_window())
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
