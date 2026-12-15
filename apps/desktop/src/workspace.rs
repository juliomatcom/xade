//! Workspace view: one `egui::Window` per open session or editor, auto-tiled into a grid.

pub mod diff;
pub mod editor;
pub mod file_ops;
pub mod file_tree;
pub mod find;
pub mod git;
pub mod scope;
pub mod terminal;

use std::collections::HashMap;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Id, Order, Rect};
use tokio::sync::mpsc::UnboundedSender;
use xade_core::{AgentProvider, MultiSessionId, ProviderId, SessionId};
use xade_runtime::ManagerCmd;

use crate::agents::teams::modal::Tab;
use crate::app::{App, SessionVm};
use crate::chat::media::MediaCache;
use crate::settings::config::SendMode;
use crate::settings::theme;
use crate::windows::database::{self, DatabaseVm};
use crate::windows::guide::{self, GuideVm};
use crate::windows::multi::{self, MultiSessionVm};
use crate::windows::session;
use crate::workspace::diff::modal::{self, ModalAction};
use crate::workspace::editor::{EditorId, EditorVm};
use crate::workspace::terminal::{TerminalId, TerminalVm};

#[cfg(test)]
mod tests;
mod tiling;
mod window;

pub use tiling::*;
use window::*;

const GAP: f32 = 6.0;
const DEFAULT_SIZE: [f32; 2] = [520.0, 640.0];
const CASCADE: f32 = 28.0;
/// Smallest tile `tile_rects` makes while the area allows it.
const MIN_TILE: [f32; 2] = [380.0, 300.0];
/// How far a window may drift from its tile before auto-tiling turns off.
const MOVE_TOLERANCE: f32 = 3.0;
/// How long after the sidebar stops moving before windows re-tile.
pub const SIDEBAR_RETILE_DEBOUNCE: Duration = Duration::from_millis(120);
/// Minimum sidebar edge shift that counts as a move (ignores subpixel noise).
const SIDEBAR_MOVE_EPS: f32 = 0.5;

/// An open window: a session, multi-session, editor, terminal or the guide, tiled alike in open
/// order.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum WindowKind {
    Session(SessionId),
    MultiSession(MultiSessionId),
    Editor(EditorId),
    Terminal(TerminalId),
    Guide,
    /// Live statistics and schema of the SQLite database.
    Database,
}

impl WindowKind {
    pub fn session(self) -> Option<SessionId> {
        match self {
            WindowKind::Session(id) => Some(id),
            WindowKind::MultiSession(_)
            | WindowKind::Editor(_)
            | WindowKind::Terminal(_)
            | WindowKind::Guide
            | WindowKind::Database => None,
        }
    }
}

pub fn win_id(kind: WindowKind) -> Id {
    Id::unique(kind)
}

/// A window's state while it is taken out of `App` for drawing.
enum Taken {
    Session(Box<SessionVm>),
    Multi {
        vm: Box<MultiSessionVm>,
        members: HashMap<SessionId, SessionVm>,
    },
    Editor(Box<EditorVm>),
    Terminal(TerminalId, Box<TerminalVm>),
    Guide(GuideVm),
    Database(Box<DatabaseVm>),
}

type Geom<'a> = (&'a mut bool, &'a mut Option<Rect>, &'a mut Option<Rect>);

impl Taken {
    /// `(collapsed, window_rect, apply_rect)` of any window kind.
    fn geom(&mut self) -> Geom<'_> {
        match self {
            Taken::Session(vm) => (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect),
            Taken::Multi { vm, .. } => (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect),
            Taken::Editor(vm) => (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect),
            Taken::Terminal(_, vm) => (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect),
            Taken::Guide(vm) => (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect),
            Taken::Database(vm) => (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect),
        }
    }
}

pub(crate) fn geom_of(app: &mut App, kind: WindowKind) -> Option<Geom<'_>> {
    match kind {
        WindowKind::Session(id) => app
            .sessions
            .get_mut(&id)
            .map(|vm| (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect)),
        WindowKind::MultiSession(id) => app
            .multi_sessions
            .get_mut(&id)
            .map(|vm| (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect)),
        WindowKind::Editor(id) => app
            .editors
            .map
            .get_mut(&id)
            .map(|vm| (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect)),
        WindowKind::Terminal(id) => app
            .terminals
            .get_mut(id)
            .map(|vm| (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect)),
        WindowKind::Guide => app
            .guide
            .as_mut()
            .map(|vm| (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect)),
        WindowKind::Database => app
            .database
            .as_mut()
            .map(|vm| (&mut vm.collapsed, &mut vm.window_rect, &mut vm.apply_rect)),
    }
}

/// What session views need from `App` while their `SessionVm` is borrowed out of it.
pub struct Env<'a> {
    pub cmd_tx: &'a UnboundedSender<ManagerCmd>,
    pub providers: &'a [Arc<dyn AgentProvider>],
    /// Providers a session can be forked to: every available one.
    pub fork_targets: &'a [ProviderId],
    pub maximized: Option<SessionId>,
    pub send_mode: SendMode,
    /// When true, plain Enter sends the prompt and Shift+Enter inserts a newline.
    pub send_on_enter: bool,
    /// The text box breaks long words anywhere (`input_break_all`).
    pub break_all: bool,
    /// `<ide_opened_file>` tag for the file the user last had open, sent ahead of prompts.
    pub ide_context: Option<&'a str>,
    /// This window is the focused one: its header is highlighted.
    pub focused: bool,
    /// The pictures chat shows.
    pub media: &'a MediaCache,
    /// Takes the working tree's snapshot before a turn's prompt goes out; `None` sends at once.
    pub presnap: Option<&'a crate::app::PreSnap>,
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let area = ui.available_rect_before_wrap();
    let kinds: Vec<WindowKind> = app
        .open_windows
        .iter()
        .copied()
        .filter(|k| app.window_exists(*k))
        .collect();
    if kinds.is_empty() {
        ui.label(
            egui::RichText::new(crate::i18n::t().workspace.workspace_opening_session)
                .color(theme::text_muted()),
        );
        return;
    }
    let tiles = layout(
        area,
        kinds.len(),
        app.maximized
            .and_then(|m| kinds.iter().position(|k| *k == m)),
    );
    let sidebar_retile = app.tiling.poll_sidebar(area.left(), Instant::now());
    if let SidebarRetile::Waiting(wait) = sidebar_retile {
        ctx.request_repaint_after(wait);
    }
    let sidebar_waiting = matches!(sidebar_retile, SidebarRetile::Waiting(_));
    let area_changed = if sidebar_waiting {
        (app.tiling.area.right() - area.right()).abs() > MOVE_TOLERANCE
            || (app.tiling.area.top() - area.top()).abs() > MOVE_TOLERANCE
            || (app.tiling.area.bottom() - area.bottom()).abs() > MOVE_TOLERANCE
    } else {
        differs(app.tiling.area, area)
    };
    let retile = app.tiling.auto
        && (app.tiling.ids != kinds || area_changed || app.tiling.area.is_negative());
    if retile {
        app.tiling.ids = kinds.clone();
        app.tiling.area = area;
        app.tiling.sidebar_moved_at = None;
        for (kind, (rect, collapsed)) in kinds.iter().zip(&tiles) {
            if let Some((c, _, apply)) = geom_of(app, *kind) {
                *apply = Some(*rect);
                *c = *collapsed;
            }
        }
    }

    if let Some(WindowKind::Session(_) | WindowKind::MultiSession(_)) = app.focused {
        app.last_chat = app.focused;
    }
    if let Some(WindowKind::Editor(id)) = app.focused {
        app.editors.last_focused = Some(id);
    }
    let ide_context = app.editors.ide_context();
    let presnap = crate::app::PreSnap {
        rt: app.rt.clone(),
        bridge: app.bridge.clone(),
    };
    let mut closes = Vec::new();
    let mut reloads = Vec::new();
    let mut forks = Vec::new();
    let mut renames = Vec::new();
    let mut multi_renames = Vec::new();
    let mut attaches = Vec::new();
    let mut indexes = Vec::new();
    let mut images = Vec::new();
    let mut opens = Vec::new();
    // Kept apart: a web page linked in chat opens in the browser.
    let mut chat_links = Vec::new();
    let mut reveals = Vec::new();
    let mut explorers = Vec::new();
    let mut toggle_max = None;
    let mut user_moved = false;
    let mut pressed = None;
    let mut prev_min = area.min;
    let mut errors = Vec::new();
    let mut highlights = Vec::new();
    let pointer_down = ctx.input(|i| i.pointer.any_pressed());
    let (hover_pos, press_origin, primary_down, primary_pressed, non_primary_down) =
        ctx.input(|i| {
            (
                i.pointer.hover_pos(),
                i.pointer.press_origin(),
                i.pointer.primary_down(),
                i.pointer.primary_pressed(),
                i.pointer.secondary_down() || i.pointer.middle_down(),
            )
        });
    let (side_grab, corner_grab) = {
        let style = ctx.global_style();
        (
            style.interaction.resize_grab_radius_side,
            style.interaction.resize_grab_radius_corner,
        )
    };
    let press_layer = ctx
        .pointer_interact_pos()
        .filter(|_| pointer_down)
        .and_then(|p| ctx.layer_id_at(p));
    let fork_targets = app.selectable_providers();
    let guide_rows = match app.guide {
        Some(_) => guide::rows(app),
        None => Vec::new(),
    };
    let mut guide_action = None;
    let writer_alive = app.writer.is_alive();
    let mut refresh_database = false;
    let mut export_backup = false;
    let mut edit_team = None;
    let mut promote_multi = None;
    let mut review = None;
    for (i, kind) in kinds.iter().enumerate() {
        let taken = match *kind {
            WindowKind::Session(id) => app
                .sessions
                .remove(&id)
                .map(|vm| Taken::Session(Box::new(vm))),
            WindowKind::MultiSession(id) => app.multi_sessions.remove(&id).map(|vm| {
                let mut members = HashMap::with_capacity(vm.member_ids.len());
                for &sid in &vm.member_ids {
                    if let Some(m) = app.sessions.remove(&sid) {
                        members.insert(sid, m);
                    }
                }
                Taken::Multi {
                    vm: Box::new(vm),
                    members,
                }
            }),
            WindowKind::Editor(id) => app
                .editors
                .map
                .remove(&id)
                .map(|vm| Taken::Editor(Box::new(vm))),
            WindowKind::Terminal(id) => app
                .terminals
                .remove(id)
                .map(|vm| Taken::Terminal(id, Box::new(vm))),
            WindowKind::Guide => app.guide.take().map(Taken::Guide),
            WindowKind::Database => app.database.take().map(|vm| Taken::Database(Box::new(vm))),
        };
        let Some(mut taken) = taken else {
            continue;
        };
        let text_options = editor::TextOptions {
            show_whitespace: app.config.show_whitespace,
            word_wrap: app.config.word_wrap,
            insert_spaces: app.config.insert_spaces,
            tab_size: app.config.tab_size,
        };
        let focused = app.focused == Some(*kind);
        let env = Env {
            cmd_tx: &app.cmd_tx,
            providers: &app.providers,
            fork_targets: &fork_targets,
            maximized: app.maximized.and_then(WindowKind::session),
            send_mode: app.config.send_while_running,
            send_on_enter: app.config.send_on_enter,
            break_all: app.config.input_break_all,
            ide_context: ide_context.as_deref(),
            focused,
            media: &app.media,
            presnap: Some(&presnap),
        };
        let is_maximized = app.maximized == Some(*kind);
        let collapsed = *taken.geom().0;
        let wid = win_id(*kind);
        let known_rect = ctx.memory(|m| m.area_rect(wid)).or(*taken.geom().1);
        // Decide movability at press (or hover) and latch it until release so moving or resizing
        // the window away from `press_origin` never cancels an in-flight drag.
        let latch_id = wid.with("drag_allowed");
        let movable = if non_primary_down {
            false
        } else if primary_down && !primary_pressed {
            ctx.data(|d| d.get_temp::<bool>(latch_id)).unwrap_or(false)
        } else {
            let allowed = window_movable(
                known_rect,
                collapsed,
                side_grab,
                corner_grab,
                hover_pos,
                press_origin,
                primary_down,
                non_primary_down,
            );
            ctx.data_mut(|d| d.insert_temp(latch_id, allowed));
            allowed
        };
        let applying = taken.geom().2.take();
        let default_pos = if i > 0 {
            prev_min + egui::vec2(CASCADE, CASCADE)
        } else {
            prev_min
        };
        let fill = match kind {
            WindowKind::Session(_)
            | WindowKind::MultiSession(_)
            | WindowKind::Guide
            | WindowKind::Database => theme::bg_window(),
            WindowKind::Editor(_) | WindowKind::Terminal(_) => theme::bg_file(),
        };
        let win = window(
            win_id(*kind),
            fill,
            collapsed,
            movable,
            area,
            applying,
            default_pos,
        );
        let mut out = session::ViewOut::default();
        let shown = catch_unwind(AssertUnwindSafe(|| {
            win.show(&ctx, |ui| match &mut taken {
                Taken::Session(vm) => out = session::show(ui, vm, &mut app.md_cache, &env),
                Taken::Multi { vm, members } => {
                    out = multi::show(ui, vm, members, &mut app.md_cache, &env, is_maximized);
                }
                Taken::Editor(vm) => {
                    let o = editor::show(
                        ui,
                        vm,
                        &mut app.md_cache,
                        is_maximized,
                        focused,
                        text_options,
                    );
                    out = o.view;
                    errors.extend(o.error);
                    highlights.extend(o.highlight);
                }
                Taken::Terminal(id, vm) => {
                    out = terminal::view::show(ui, *id, vm, is_maximized, focused);
                }
                Taken::Guide(vm) => {
                    out = guide::show(ui, vm, &guide_rows, is_maximized, focused);
                }
                Taken::Database(vm) => {
                    out = database::show(ui, vm, writer_alive, is_maximized, focused);
                }
            })
        }));
        let resp = match shown {
            Ok(resp) => resp,
            Err(payload) => {
                // The window's state was taken out of `app`; put it back before the frame guard
                // reports the panic, or the session would vanish from the UI.
                match (taken, *kind) {
                    (Taken::Session(vm), WindowKind::Session(id)) => {
                        app.sessions.insert(id, *vm);
                    }
                    (Taken::Multi { vm, members }, WindowKind::MultiSession(id)) => {
                        app.sessions.extend(members);
                        app.multi_sessions.insert(id, *vm);
                    }
                    (Taken::Editor(vm), WindowKind::Editor(id)) => {
                        app.editors.map.insert(id, *vm);
                    }
                    (Taken::Terminal(id, vm), _) => app.terminals.put(id, *vm),
                    (Taken::Guide(vm), WindowKind::Guide) => app.guide = Some(vm),
                    (Taken::Database(vm), WindowKind::Database) => app.database = Some(*vm),
                    _ => {}
                }
                resume_unwind(payload)
            }
        };
        let mut collapsed = collapsed;
        let mut window_rect = *taken.geom().1;
        if let Some(resp) = &resp {
            let rect = resp.response.rect;
            prev_min = rect.min;
            if applying.is_none() && !collapsed {
                window_rect = Some(rect);
                if app.tiling.auto && !retile && !sidebar_waiting && differs(rect, tiles[i].0) {
                    user_moved = true;
                }
            }
            if press_layer == Some(resp.response.layer_id) {
                pressed = Some(*kind);
            }
        }
        let mut apply_rect = None;
        if out.maximize {
            toggle_max = Some(*kind);
        } else if out.collapse && app.maximized.is_some_and(|m| m != *kind) {
            // Expanding a minimized window while another is maximized hands the maximize over.
            toggle_max = Some(*kind);
        } else if out.collapse {
            let rect = window_rect.unwrap_or(tiles[i].0);
            apply_rect = Some(if collapsed {
                rect
            } else {
                Rect::from_min_size(rect.min, egui::vec2(rect.width(), session::HEADER_HEIGHT))
            });
            collapsed = !collapsed;
        }
        if out.close {
            closes.push(*kind);
        }
        if let (true, WindowKind::Session(id)) = (out.reload, *kind) {
            reloads.push(id);
        }
        if let (Some(to), WindowKind::Session(id)) = (out.fork, *kind) {
            forks.push((id, to));
        }
        if let (true, WindowKind::Session(id)) = (out.promote_multi, *kind) {
            promote_multi = Some(id);
        }
        if let (Some(by), WindowKind::Session(id)) = (out.review, *kind) {
            review = Some((id, by));
        }
        if let (Some(title), WindowKind::Session(id)) = (out.rename.as_deref(), *kind) {
            renames.push((id, title.to_string()));
        }
        if let (Some(title), WindowKind::MultiSession(id)) = (out.rename.take(), *kind) {
            multi_renames.push((id, title));
        }
        if out.attach && matches!(kind, WindowKind::Session(_) | WindowKind::MultiSession(_)) {
            attaches.push(*kind);
        }
        if let Some(img) = out.pasted_image.take() {
            if matches!(kind, WindowKind::Session(_) | WindowKind::MultiSession(_)) {
                images.push((*kind, img));
            }
        }
        if out.index_files && matches!(kind, WindowKind::Session(_) | WindowKind::MultiSession(_)) {
            indexes.push(*kind);
        }
        chat_links.extend(out.open_file.take());
        reveals.extend(out.reveal_in_sidebar.take());
        explorers.extend(out.reveal_in_explorer.take());
        guide_action = guide_action.or(out.guide);
        refresh_database |= out.refresh_database;
        export_backup |= out.export_backup;
        edit_team = edit_team.or(out.edit_team);
        {
            let (c, w, a) = taken.geom();
            *c = collapsed;
            *w = window_rect;
            if apply_rect.is_some() {
                *a = apply_rect;
            }
        }
        match taken {
            Taken::Session(vm) => {
                if let WindowKind::Session(id) = *kind {
                    app.sessions.insert(id, *vm);
                    if let Some(vm) = app.sessions.get_mut(&id) {
                        let env = Env {
                            cmd_tx: &app.cmd_tx,
                            providers: &app.providers,
                            fork_targets: &fork_targets,
                            maximized: app.maximized.and_then(WindowKind::session),
                            send_mode: app.config.send_while_running,
                            send_on_enter: app.config.send_on_enter,
                            break_all: app.config.input_break_all,
                            ide_context: ide_context.as_deref(),
                            focused,
                            media: &app.media,
                            presnap: Some(&presnap),
                        };
                        opens.extend(diff_modal_for(&ctx, id, vm, &env));
                    }
                }
            }
            Taken::Multi { vm, members } => {
                if let WindowKind::MultiSession(id) = *kind {
                    let ordered_ids = vm.member_ids.clone();
                    let show_diff = !vm.collapsed;
                    app.sessions.extend(members);
                    app.multi_sessions.insert(id, *vm);
                    if show_diff {
                        // Draw at most one diff modal per frame in deterministic roster order.
                        for sid in ordered_ids {
                            if app.sessions.get(&sid).is_some_and(|m| m.diff.is_some()) {
                                if let Some(m) = app.sessions.get_mut(&sid) {
                                    let env = Env {
                                        cmd_tx: &app.cmd_tx,
                                        providers: &app.providers,
                                        fork_targets: &fork_targets,
                                        maximized: app.maximized.and_then(WindowKind::session),
                                        send_mode: app.config.send_while_running,
                                        send_on_enter: app.config.send_on_enter,
                                        break_all: app.config.input_break_all,
                                        ide_context: ide_context.as_deref(),
                                        focused,
                                        media: &app.media,
                                        presnap: Some(&presnap),
                                    };
                                    opens.extend(diff_modal_for(&ctx, sid, m, &env));
                                }
                                break;
                            }
                        }
                    }
                }
            }
            Taken::Editor(vm) => {
                if let WindowKind::Editor(id) = *kind {
                    app.editors.map.insert(id, *vm);
                }
            }
            Taken::Terminal(id, vm) => app.terminals.put(id, *vm),
            Taken::Guide(vm) => app.guide = Some(vm),
            Taken::Database(vm) => app.database = Some(*vm),
        }
    }
    for job in highlights {
        app.highlight_later(job);
    }
    if let Some(e) = errors.pop() {
        app.report(crate::app::errors::ErrorReport::new(
            crate::i18n::t().workspace.workspace_reload_failed,
            e,
        ));
    }

    if let Some(kind) = toggle_max {
        app.maximized = if app.maximized == Some(kind) {
            None
        } else {
            Some(kind)
        };
        app.tiling.retile();
        app.raise = Some(kind);
    }
    if user_moved && toggle_max.is_none() {
        app.tiling.auto = false;
    }
    if let Some(kind) = pressed {
        let changed = app.focused != Some(kind);
        app.focused = Some(kind);
        if changed {
            app.request_composer_focus(kind);
            ctx.request_repaint();
        }
    }
    if let Some(kind) = app.raise.take() {
        ctx.move_to_top(egui::LayerId::new(Order::Middle, win_id(kind)));
    }
    for kind in closes {
        match kind {
            WindowKind::Session(id) => app.close_session(id),
            WindowKind::MultiSession(id) => app.close_multi_session(id),
            WindowKind::Editor(id) => app.request_close_editor(id),
            WindowKind::Terminal(id) => app.close_terminal(id),
            WindowKind::Guide => app.close_guide(),
            WindowKind::Database => app.close_database(),
        }
    }
    if let Some(team) = edit_team {
        app.open_teams(Some(team), Tab::Members);
    }
    if refresh_database {
        app.refresh_database();
    }
    if export_backup {
        app.export_backup();
    }
    match guide_action {
        Some(guide::GuideAction::CheckAgain) => app.recheck_providers(),
        Some(guide::GuideAction::OpenFolder) => app.open_chosen_folder(),
        Some(guide::GuideAction::SetUpLocal) => app.open_local_models = true,
        None => {}
    }
    for (id, title) in multi_renames {
        app.rename_multi_session(id, title);
    }
    for (target, img) in images {
        app.attach_image_for(target, img);
    }
    for target in indexes {
        app.index_files_for(target);
    }
    for target in attaches {
        app.attach_dialog_for(target);
    }
    for id in reloads {
        app.reload_session(id);
    }
    for (id, to) in forks {
        app.fork_session(id, to);
    }
    if let Some(id) = promote_multi {
        app.open_promote_multi(id);
    }
    if let Some((id, by)) = review {
        app.open_review_modal(id, by);
    }
    for (id, title) in renames {
        app.rename_session(id, title);
    }
    for link in chat_links {
        app.open_chat_link(link);
    }
    for path in reveals {
        app.reveal_file_in_sidebar(&path);
    }
    for dir in explorers {
        crate::logging::open_dir(&dir);
    }
    for path in opens {
        app.open_path(path);
    }
}
