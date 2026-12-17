//! The Blast Radius view, shared by the quick modal and the Git window's tab: a control strip, a
//! verdict strip, the schematic canvas and the diff inspector. The host owns the analysis: `show`
//! returns what the user asked for and the host answers with `start` / `finish`.

mod canvas;
mod inspector;

use std::path::PathBuf;

use egui::{vec2, Align, Layout, RichText, Sense, Vec2};

use crate::i18n;
use crate::settings::theme;
use crate::ui::controls;
use crate::workspace::blast_radius::layout::{
    compute_layout, Column, FilterState, LayoutKey, SchematicLayout, VerdictFilter,
};
use xade_core::ProviderId;

use crate::workspace::blast_radius::ai::{self, AiOverlay};
use crate::workspace::blast_radius::{BlastError, BlastGraph, ChangeKind, CompareSpec, NodeId};
use crate::workspace::diff::model::DiffData;

pub const MIN_ZOOM: f32 = 0.12;
pub const MAX_ZOOM: f32 = 4.0;
const STRIP_H: f32 = 34.0;
const VERDICT_H: f32 = 28.0;
/// Callers listed in an "Ask in chat" prompt.
const PROMPT_CALLERS: usize = 8;

/// What the source bar compares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceMode {
    /// The edits of one turn: the host supplies them, the source bar is not shown.
    Turn,
    #[default]
    WorkingTree,
    Refs,
    GitHubPr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Node(LayoutKey),
    /// An index into `SchematicLayout::edges`.
    Edge(usize),
}

/// What the host should do after a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlastAction {
    /// Run this analysis: call `start`, then `finish` with its result.
    Analyze(CompareSpec),
    RefreshBranches {
        fetch: bool,
    },
    OpenEditor {
        path: PathBuf,
        line: usize,
    },
    ExpandDiff {
        path: PathBuf,
        diff: DiffData,
    },
    /// Put this in the session's message box without sending it.
    AskInChat {
        prompt: String,
    },
    /// The user picked this provider for an AI review; the host asks which model and effort, then
    /// calls `start_ai` and later `finish_ai`.
    PickAi(ProviderId),
    Close,
}

#[derive(Clone, Debug, Default)]
pub struct ShowOpts {
    /// The providers an AI review can be asked of; no AI button when empty.
    pub ai_providers: Vec<(ProviderId, &'static str)>,
    /// The Git tab's source picker (working tree, branches, PR).
    pub show_source_picker: bool,
    /// The session an `Ask in chat` goes to; no button when `None`.
    pub chat_target_label: Option<String>,
    /// `Esc` with nothing selected asks the host to close (the quick modal).
    pub esc_closes: bool,
}

/// What the AI review of the current graph holds. In memory only; any new analysis drops it.
#[derive(Default)]
pub struct AiState {
    /// Bumped by every request and cancel; an answer of an older one is dropped.
    pub gen: u64,
    pub running: bool,
    pub overlay: Option<AiOverlay>,
    /// Why the last review gave nothing, as one line.
    pub warning: Option<String>,
    /// A feedback line the user clicked: the symbol it belongs to and the line to show.
    pub mark: Option<(NodeId, usize)>,
    /// Scroll the diff to `mark` once.
    pub mark_scroll: bool,
    /// Provider and model that produced (or is running) the current AI review.
    pub reviewer: Option<(ProviderId, String)>,
    /// Timestamp until which the Copy button shows "Copied".
    pub copied_until: Option<f64>,
}

pub struct BlastRadiusState {
    /// Bumped by every `start`; a result of an older one is dropped.
    pub gen: u64,
    pub ai: AiState,
    /// `graph_fingerprint` of `graph`.
    pub graph_fp: u64,
    /// A plate to bring into view once the layout has it (a check item was clicked).
    pub reveal_pending: Option<LayoutKey>,
    pub loading: bool,
    pub error: Option<BlastError>,
    pub graph: Option<BlastGraph>,
    /// Recomputed only when the graph or the filter changes.
    pub layout: Option<SchematicLayout>,
    pub filter: FilterState,
    pub selection: Option<Selection>,
    pub pan: Vec2,
    pub zoom: f32,
    pub mode: SourceMode,
    pub base_ref: String,
    pub head_ref: String,
    pub pr_input: String,
    pub branches: Vec<String>,
    /// The filter the layout was computed with.
    laid_out_with: Option<FilterState>,
    /// Frame the schematic once the canvas size is known.
    fit_pending: bool,
    /// Give the canvas the keyboard once it has something to show.
    focus_pending: bool,
    /// User-resizable height of the AI review summary panel above the schematic.
    ai_summary_h: f32,
}

impl Default for BlastRadiusState {
    fn default() -> Self {
        Self {
            gen: 0,
            ai: AiState::default(),
            graph_fp: 0,
            reveal_pending: None,
            loading: false,
            error: None,
            graph: None,
            layout: None,
            filter: FilterState::default(),
            selection: None,
            pan: Vec2::ZERO,
            zoom: 1.0,
            mode: SourceMode::default(),
            base_ref: String::new(),
            head_ref: String::new(),
            pr_input: String::new(),
            branches: Vec::new(),
            laid_out_with: None,
            fit_pending: false,
            focus_pending: false,
            ai_summary_h: 130.0,
        }
    }
}

impl BlastRadiusState {
    /// Back to a blank view (another repo or source). The generation moves on, so a late answer
    /// of the old analysis (already queued) cannot match.
    pub fn reset(&mut self) {
        *self = Self {
            gen: self.gen.wrapping_add(1),
            ai: AiState {
                gen: self.ai.gen + 1,
                ..AiState::default()
            },
            ..Self::default()
        };
    }

    /// Marks an analysis as running and returns its generation.
    pub fn start(&mut self) -> u64 {
        self.drop_ai();
        self.gen += 1;
        self.loading = true;
        self.error = None;
        self.gen
    }

    /// Takes the result of the analysis of generation `gen`; false when a newer one superseded it.
    /// Installs a graph whose initial layout and fingerprint were computed off the UI thread.
    pub fn finish_ready(
        &mut self,
        gen: u64,
        result: Result<(BlastGraph, SchematicLayout, FilterState, u64), BlastError>,
    ) -> bool {
        if gen != self.gen {
            return false;
        }
        self.loading = false;
        match result {
            Ok((graph, layout, laid_out_with, graph_fp)) => {
                self.drop_ai();
                self.graph_fp = graph_fp;
                self.reveal_pending = None;
                self.graph = Some(graph);
                if self.filter == laid_out_with {
                    self.layout = Some(layout);
                    self.laid_out_with = Some(laid_out_with);
                } else {
                    self.layout = None;
                    self.laid_out_with = None;
                }
                self.selection = None;
                self.error = None;
                self.fit_pending = true;
                self.focus_pending = true;
            }
            Err(e) => {
                self.graph = None;
                self.layout = None;
                self.laid_out_with = None;
                self.selection = None;
                self.error = Some(e);
            }
        }
        true
    }

    pub fn finish(&mut self, gen: u64, result: Result<BlastGraph, BlastError>) -> bool {
        if gen != self.gen {
            return false;
        }
        self.loading = false;
        match result {
            Ok(graph) => self.set_graph(graph),
            Err(e) => {
                self.graph = None;
                self.layout = None;
                self.laid_out_with = None;
                self.selection = None;
                self.error = Some(e);
            }
        }
        true
    }

    pub fn set_graph(&mut self, graph: BlastGraph) {
        self.drop_ai();
        self.graph_fp = ai::graph_fingerprint(&graph);
        self.reveal_pending = None;
        self.graph = Some(graph);
        self.layout = None;
        self.laid_out_with = None;
        self.selection = None;
        self.error = None;
        self.fit_pending = true;
        self.focus_pending = true;
    }

    /// Forgets the AI review: its answer, a running request and the noise filter it fed.
    fn drop_ai(&mut self) {
        self.ai = AiState {
            gen: self.ai.gen + 1,
            ..AiState::default()
        };
        self.filter.noise.clear();
        self.filter.hide_noise = false;
    }

    /// Marks an AI review as running and returns what its answer must still match: its
    /// generation and the graph it is about. `None` without a graph or while one is running.
    pub fn start_ai(&mut self) -> Option<(u64, u64)> {
        if self.graph.is_none() || self.loading || self.ai.running {
            return None;
        }
        self.drop_ai();
        self.ai.running = true;
        Some((self.ai.gen, self.graph_fp))
    }

    /// Stops waiting for the AI review (the host drops its task); a late answer is ignored.
    pub fn cancel_ai(&mut self) {
        if self.ai.running {
            self.ai.gen += 1;
            self.ai.running = false;
        }
    }

    /// Takes the answer of the AI review of generation `gen` about the graph `graph_fp`; false
    /// when it is stale. A failure leaves the schematic as it was, with a one-line warning.
    pub fn finish_ai(
        &mut self,
        gen: u64,
        graph_fp: u64,
        result: Result<AiOverlay, String>,
    ) -> bool {
        if gen != self.ai.gen || graph_fp != self.graph_fp || !self.ai.running {
            return false;
        }
        self.ai.running = false;
        match result {
            Ok(overlay) => {
                self.filter.noise = overlay
                    .refs
                    .iter()
                    .filter(|(_, r)| r.status == ai::RefStatus::FalsePositive)
                    .map(|(id, _)| id.clone())
                    .collect();
                self.ai.overlay = Some(overlay);
                self.ai.warning = None;
            }
            Err(why) => self.ai.warning = Some((i18n::t().windows.blast_ai_failed)(&why)),
        }
        true
    }

    /// The compare spec the source bar describes, when it is complete.
    pub fn spec(&self) -> Option<CompareSpec> {
        match self.mode {
            SourceMode::Turn => None,
            SourceMode::WorkingTree => Some(CompareSpec::WorkingTree),
            SourceMode::Refs => {
                let (base, head) = (self.base_ref.trim(), self.head_ref.trim());
                (!base.is_empty() && !head.is_empty()).then(|| CompareSpec::Refs {
                    base: base.to_string(),
                    head: head.to_string(),
                })
            }
            SourceMode::GitHubPr => {
                let pr = self.pr_input.trim();
                (!pr.is_empty()).then(|| CompareSpec::GitHubPr(pr.to_string()))
            }
        }
    }

    /// A verdict count toggles its filter: a second click shows everything again.
    pub fn toggle_verdict(&mut self, v: VerdictFilter) {
        self.filter.verdict = if self.filter.verdict == v {
            VerdictFilter::All
        } else {
            v
        };
    }

    /// Lays the graph out again if it or the filter changed since the last frame.
    pub fn ensure_layout(&mut self) {
        let Some(graph) = &self.graph else {
            self.layout = None;
            self.laid_out_with = None;
            return;
        };
        if self.layout.is_some() && self.laid_out_with.as_ref() == Some(&self.filter) {
            return;
        }
        let layout = compute_layout(graph, &self.filter);
        let kept = match &self.selection {
            Some(Selection::Node(k)) => layout.nodes.iter().any(|n| &n.key == k),
            // Edge numbers mean something else in the new layout.
            Some(Selection::Edge(_)) | None => false,
        };
        if !kept {
            self.selection = None;
        }
        self.layout = Some(layout);
        self.laid_out_with = Some(self.filter.clone());
    }

    /// The plates of the Modified column, top to bottom.
    pub fn modified_keys(&self) -> Vec<LayoutKey> {
        self.layout
            .as_ref()
            .map(modified_keys_of)
            .unwrap_or_default()
    }

    /// Selects the next (or previous) Modified plate, wrapping around.
    pub fn cycle(&mut self, forward: bool) -> Option<LayoutKey> {
        let keys = self.modified_keys();
        self.cycle_among(&keys, forward)
    }

    /// Like `cycle`, over the plates of a layout the caller holds (the canvas takes it out of
    /// the state while it draws).
    pub fn cycle_in(&mut self, layout: &SchematicLayout, forward: bool) -> Option<LayoutKey> {
        self.cycle_among(&modified_keys_of(layout), forward)
    }

    fn cycle_among(&mut self, keys: &[LayoutKey], forward: bool) -> Option<LayoutKey> {
        if keys.is_empty() {
            return None;
        }
        let at = match &self.selection {
            Some(Selection::Node(k)) => keys.iter().position(|x| x == k),
            _ => None,
        };
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => keys.len() - 1,
            (Some(i), true) => (i + 1) % keys.len(),
            (Some(i), false) => (i + keys.len() - 1) % keys.len(),
        };
        let key = keys[next].clone();
        self.selection = Some(Selection::Node(key.clone()));
        Some(key)
    }

    /// Selects a changed symbol, opening its file first when it is folded away.
    pub fn select_symbol(&mut self, id: &NodeId) {
        let shown = self.layout.as_ref().is_some_and(|l| shows_symbol(l, id));
        self.select_symbol_shown(id, shown);
    }

    /// Like `select_symbol`, over a layout the caller holds (the inspector takes it out of the
    /// state while it draws, so `self.layout` is empty then).
    pub fn select_symbol_in(&mut self, layout: &SchematicLayout, id: &NodeId) {
        self.select_symbol_shown(id, shows_symbol(layout, id));
    }

    fn select_symbol_shown(&mut self, id: &NodeId, shown: bool) {
        let key = LayoutKey::Symbol(id.clone());
        if !shown {
            self.filter.collapsed_files.remove(&id.path);
            self.filter.expanded_files.insert(id.path.clone());
        }
        self.selection = Some(Selection::Node(key));
    }

    /// Zooms by `factor` keeping the point `anchor` (relative to the canvas) where it is.
    pub fn zoom_at(&mut self, anchor: Vec2, factor: f32) {
        let zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let content = (anchor - self.pan) / self.zoom;
        self.pan = anchor - content * zoom;
        self.zoom = zoom;
    }

    /// Frames a schematic of size `b` in a canvas of `view` size.
    pub fn fit_bounds(&mut self, b: Vec2, view: Vec2) {
        if b.x <= 0.0 || b.y <= 0.0 || view.x <= 0.0 || view.y <= 0.0 {
            return;
        }
        // Fit all columns across the width; on tall graphs keep text legible instead of shrinking
        // to microscopic boxes.
        let by_w = view.x / b.x;
        let by_h = view.y / b.y;
        self.zoom = by_w.min(by_h.max(0.72)).clamp(MIN_ZOOM, 1.0);
        self.pan = vec2(((view.x - b.x * self.zoom) / 2.0).max(0.0), 0.0);
    }
}

fn shows_symbol(layout: &SchematicLayout, id: &NodeId) -> bool {
    let key = LayoutKey::Symbol(id.clone());
    layout.nodes.iter().any(|n| n.key == key)
}

fn modified_keys_of(layout: &SchematicLayout) -> Vec<LayoutKey> {
    layout
        .nodes
        .iter()
        .filter(|n| n.column == Column::Modified)
        .map(|n| n.key.clone())
        .collect()
}

/// What the "Ask in chat" button puts in the message box for the changed symbol `id`: where it
/// is and who calls it.
pub fn ask_prompt(graph: &BlastGraph, id: &NodeId, ai: Option<&AiOverlay>) -> Option<String> {
    let node = graph.nodes.get(id)?;
    let t = &i18n::t().windows;
    let change = match node.change {
        Some(ChangeKind::Signature) => t.blast_kind_signature,
        Some(ChangeKind::Deleted) => t.blast_kind_deleted,
        Some(ChangeKind::Added) => t.blast_kind_added,
        _ => t.blast_kind_modified,
    };
    let target = format!("@{}:{} ({})", id.path, id.start_line, id.symbol);
    let callers: Vec<String> = graph
        .edges
        .iter()
        .filter(|e| &e.to == id)
        .take(PROMPT_CALLERS)
        .map(|e| {
            format!(
                "- @{}:{} ({})",
                e.from.path,
                e.call_line.unwrap_or(e.from.start_line),
                e.from.symbol
            )
        })
        .collect();
    let mut prompt = if callers.is_empty() {
        (t.blast_prompt_alone)(&target, change)
    } else {
        (t.blast_prompt)(&target, change, &callers.join("\n"))
    };
    if let Some(notes) = ai.and_then(|o| ai_notes(o, id)) {
        prompt.push_str(&(t.blast_ai_prompt)(&notes));
    }
    Some(prompt)
}

/// What an AI review said about the whole change and about `id`, as quoted lines.
fn ai_notes(o: &AiOverlay, id: &NodeId) -> Option<String> {
    let t = &i18n::t().windows;
    let mut lines: Vec<String> = Vec::new();
    if !o.what.is_empty() {
        lines.push(o.what.clone());
    }
    lines.extend(o.check.iter().map(|c| format!("- {}", c.text)));
    if let Some(note) = o.symbol(id) {
        if !note.intent.is_empty() {
            lines.push(note.intent.clone());
        }
        for f in &note.feedback {
            let tag = match f.kind {
                ai::FeedbackKind::Bug => t.blast_ai_tag_bug,
                ai::FeedbackKind::Risk => t.blast_ai_tag_risk,
                ai::FeedbackKind::Check => t.blast_ai_tag_check,
            };
            let at = f.line.map(t.blast_ai_at_line).unwrap_or_default();
            lines.push(format!("- {tag}{at}: {}", f.text));
        }
    }
    (!lines.is_empty()).then(|| {
        lines
            .iter()
            .map(|l| format!("> {l}"))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// The words of an analysis error.
pub fn error_text(e: &BlastError) -> String {
    let t = &i18n::t().windows;
    match e {
        BlastError::GitMissing => t.blast_err_git_missing.into(),
        BlastError::NotARepo => t.blast_err_not_repo.into(),
        BlastError::GhMissing => t.blast_err_gh_missing.into(),
        BlastError::GhUnauthenticated => t.blast_err_gh_auth.into(),
        BlastError::PrNotLocal => t.blast_err_pr_not_local.into(),
        BlastError::Failed(why) => (t.blast_err_failed)(why),
    }
}

/// The icon button that opens the quick modal, drawn before a Review button.
pub fn open_button(ui: &mut egui::Ui, enabled: bool) -> bool {
    let t = &i18n::t().windows;
    let button = controls::secondary_icon_button(ui, crate::ui::icons::BLAST_RADIUS);
    let resp = ui.add_enabled(enabled, button);
    controls::paint_button_glyph(ui, &resp, crate::ui::icons::BLAST_RADIUS);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, t.blast_button_tip));
    let clicked = resp.clicked();
    resp.on_hover_text(t.blast_button_tip);
    clicked
}

/// One frame of the view. The host handles the returned action.
pub fn show(
    ui: &mut egui::Ui,
    state: &mut BlastRadiusState,
    opts: &ShowOpts,
) -> Option<BlastAction> {
    state.ensure_layout();
    let mut action = control_strip(ui, state, opts);
    verdict_strip(ui, state);
    ai_summary(ui, state, opts);
    let area = ui.available_rect_before_wrap();
    let split = (area.width() * 0.65).round();
    let canvas_rect = egui::Rect::from_min_size(area.min, vec2(split, area.height()));
    let side_rect =
        egui::Rect::from_min_max(egui::pos2(area.min.x + split + 1.0, area.min.y), area.max);
    ui.painter().vline(
        area.min.x + split,
        area.y_range(),
        egui::Stroke::new(1.0, theme::border()),
    );
    let from_canvas = canvas::show(ui, state, canvas_rect, opts);
    let from_side = ui
        .scope_builder(egui::UiBuilder::new().max_rect(side_rect), |ui| {
            inspector::show(ui, state, opts)
        })
        .inner;
    action = action.or(from_canvas).or(from_side);
    action
}

fn border_below(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, theme::border()),
    );
}

fn control_strip(
    ui: &mut egui::Ui,
    state: &mut BlastRadiusState,
    opts: &ShowOpts,
) -> Option<BlastAction> {
    let t = &i18n::t().windows;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), STRIP_H), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::bg_window());
    border_below(ui, rect);
    let mut action = None;
    let inner = egui::UiBuilder::new()
        .max_rect(rect.shrink2(vec2(8.0, 3.0)))
        .layout(Layout::left_to_right(Align::Center));
    ui.scope_builder(inner, |ui| {
        if opts.show_source_picker {
            for (mode, label) in [
                (SourceMode::WorkingTree, t.blast_source_tree),
                (SourceMode::Refs, t.blast_source_refs),
                (SourceMode::GitHubPr, t.blast_source_pr),
            ] {
                if controls::toggle(ui, state.mode == mode, label).clicked() && state.mode != mode {
                    state.mode = mode;
                    state.cancel_ai();
                    if mode == SourceMode::Refs && state.branches.is_empty() {
                        action = Some(BlastAction::RefreshBranches { fetch: false });
                    }
                }
            }
            match state.mode {
                SourceMode::Refs => {
                    branch_picker(
                        ui,
                        "blast_base",
                        t.blast_base,
                        &state.branches,
                        &mut state.base_ref,
                    );
                    ui.label(RichText::new("\u{2192}").small().color(theme::text_muted()));
                    branch_picker(
                        ui,
                        "blast_head",
                        t.blast_head,
                        &state.branches,
                        &mut state.head_ref,
                    );
                    if ui
                        .add(egui::Button::new(crate::ui::icons::RETRY))
                        .on_hover_text(t.blast_refresh_branches)
                        .clicked()
                    {
                        action = Some(BlastAction::RefreshBranches { fetch: true });
                    }
                }
                SourceMode::GitHubPr => {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.pr_input)
                            .hint_text(t.blast_pr_hint)
                            .desired_width(170.0),
                    )
                    .on_hover_text(t.blast_pr_note);
                }
                SourceMode::WorkingTree | SourceMode::Turn => {}
            }
            let spec = state.spec();
            let ready = spec.is_some() && !state.loading;
            if ui
                .add_enabled(ready, controls::primary_button(t.blast_analyze))
                .clicked()
            {
                if let Some(spec) = spec {
                    action = Some(BlastAction::Analyze(spec));
                }
            }
            ui.separator();
        }
        controls::checkbox(ui, &mut state.filter.hide_tests, t.blast_hide_tests);
        ui.add(
            egui::TextEdit::singleline(&mut state.filter.query)
                .hint_text(t.blast_search_hint)
                .desired_width(150.0),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(picked) = ai_controls(ui, state, opts) {
                action = Some(BlastAction::PickAi(picked));
            }
        });
    });
    action
}

/// The AI Review button (a menu of providers), or while one runs its Cancel and a running label.
/// Returns the provider chosen. Hide noise sits beside it once the answer found some.
fn ai_controls(
    ui: &mut egui::Ui,
    state: &mut BlastRadiusState,
    opts: &ShowOpts,
) -> Option<ProviderId> {
    let t = &i18n::t().windows;
    let mut picked = None;
    if state.ai.running {
        if ui.add(controls::stop_button(t.blast_ai_cancel)).clicked() {
            state.cancel_ai();
        }
        crate::ui::spinner(ui, 12.0);
        ui.label(
            RichText::new(t.blast_ai_running)
                .small()
                .color(theme::text_muted()),
        );
        return None;
    }
    if !opts.ai_providers.is_empty() {
        let ready = state.graph.is_some() && !state.loading;
        ui.add_enabled_ui(ready, |ui| {
            ui.menu_button(
                crate::ui::icons::with(crate::ui::icons::WHATS_NEW, t.blast_ai_review),
                |ui| {
                    picked = crate::windows::session::review_targets_menu(
                        ui,
                        opts.ai_providers.iter().copied(),
                    );
                },
            );
        });
    }
    if !state.filter.noise.is_empty() {
        controls::checkbox(ui, &mut state.filter.hide_noise, t.blast_ai_hide_noise);
    }
    picked
}

fn branch_picker(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    branches: &[String],
    value: &mut String,
) {
    let t = &i18n::t().windows;
    crate::ui::search_select::SearchSelect {
        id: ui.make_persistent_id(id),
        placeholder: t.blast_pick_ref,
        search_hint: t.blast_search_ref,
        empty_text: t.blast_no_ref_match,
        hover_text: Some(label),
        width: 140.0,
        max_width: Some(200.0),
        popup_width: 340.0,
        allow_custom: true,
        monospace: true,
        icon: None,
    }
    .show(ui, branches, value);
}

/// The AI review's one-paragraph summary and its checks under the verdict strip, or the one-line
/// warning of a review that gave nothing. Plain text only. Clicking a check that names a changed
/// symbol selects it.
fn ai_summary(ui: &mut egui::Ui, state: &mut BlastRadiusState, opts: &ShowOpts) {
    let t = &i18n::t().windows;
    let mut pick: Option<NodeId> = None;
    if let Some(warning) = &state.ai.warning {
        egui::Frame::new()
            .fill(theme::bg_window())
            .inner_margin(egui::Margin::symmetric(10, 3))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(RichText::new(warning).small().color(theme::warn()))
                        .truncate(),
                );
            });
        border_below(ui, ui.min_rect());
    }
    let Some(o) = &state.ai.overlay else {
        return;
    };
    if o.what.is_empty() && o.check.is_empty() {
        return;
    }
    let reviewer = state.ai.reviewer.clone();
    // The summary never takes more than 45% of what is left, so the schematic and the inspector
    // below it keep room in a short window.
    let limit = (ui.available_height() * 0.45).clamp(64.0, 520.0);
    let max_h = state.ai_summary_h.clamp(64.0, limit);
    let now = ui.input(|i| i.time);
    let copied = state.ai.copied_until.is_some_and(|until| now < until);
    let mut copy_md: Option<String> = None;
    let reviewer_label = reviewer.as_ref().map(|(provider, model)| {
        let name = opts
            .ai_providers
            .iter()
            .find(|(p, _)| p == provider)
            .map_or_else(|| format!("{provider:?}"), |(_, n)| (*n).to_string());
        if model.is_empty() {
            name
        } else {
            format!("{name} \u{b7} {model}")
        }
    });
    egui::Frame::new()
        .fill(theme::bg_window())
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // First line: provider icon + model + recommendation badge + Copy + token count.
            ui.horizontal(|ui| {
                if let Some((provider, _)) = &reviewer {
                    if let Some(tex) = crate::chat::conversation::cli_symbol(ui.ctx(), *provider) {
                        ui.add(
                            egui::Image::new(&tex)
                                .tint(crate::chat::conversation::symbol_tint(*provider))
                                .fit_to_exact_size(vec2(14.0, 14.0)),
                        );
                    }
                    if let Some(label) = &reviewer_label {
                        ui.label(RichText::new(label).small().strong().color(theme::text()));
                    }
                }
                if let Some(rec) = o.recommendation {
                    let (label, fg, bg) = match rec {
                        ai::Recommendation::Approve => {
                            (t.blast_ai_rec_approve, theme::ok(), theme::ok_bg())
                        }
                        ai::Recommendation::RequestChanges => (
                            t.blast_ai_rec_changes,
                            theme::danger(),
                            theme::diff_del_bg(),
                        ),
                        ai::Recommendation::Comment => {
                            (t.blast_ai_rec_comment, theme::warn(), theme::warn_bg())
                        }
                    };
                    egui::Frame::new()
                        .fill(bg)
                        .stroke(egui::Stroke::new(1.0, fg))
                        .corner_radius(egui::CornerRadius::ZERO)
                        .inner_margin(egui::Margin::symmetric(6, 1))
                        .show(ui, |ui| {
                            ui.label(RichText::new(label).small().monospace().strong().color(fg));
                        });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let copy_text = if copied {
                        crate::ui::icons::with(crate::ui::icons::APPROVE, t.blast_ai_copied)
                    } else {
                        crate::ui::icons::with(crate::ui::icons::COPY, t.blast_ai_copy)
                    };
                    if ui
                        .add(egui::Button::new(RichText::new(copy_text).small()))
                        .clicked()
                    {
                        if let Some(graph) = &state.graph {
                            copy_md = Some(o.to_markdown(graph, reviewer_label.as_deref()));
                        }
                    }
                    if let Some(n) = o.tokens {
                        ui.label(
                            RichText::new((t.blast_ai_tokens)(n))
                                .small()
                                .color(theme::text_muted()),
                        );
                    }
                });
            });
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("blast_ai_summary")
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if !o.what.is_empty() {
                        ui.add(
                            egui::Label::new(RichText::new(&o.what).color(theme::text())).wrap(),
                        )
                        .on_hover_text(t.blast_ai_not_sure);
                        if !o.check.is_empty() {
                            ui.add_space(4.0);
                        }
                    }
                    for c in &o.check {
                        let (sev_label, color) = match c.severity {
                            ai::Severity::Critical => (t.blast_ai_sev_critical, theme::danger()),
                            ai::Severity::Medium => (t.blast_ai_sev_medium, theme::warn()),
                            ai::Severity::Minor => (t.blast_ai_sev_minor, theme::text()),
                        };
                        ui.horizontal_wrapped(|ui| {
                            egui::Frame::new()
                                .stroke(egui::Stroke::new(1.0, color))
                                .corner_radius(egui::CornerRadius::ZERO)
                                .inner_margin(egui::Margin::symmetric(4, 0))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(sev_label).small().monospace().color(color),
                                    );
                                });
                            match &c.node {
                                Some(node) => {
                                    let resp = ui
                                        .add(
                                            egui::Label::new(RichText::new(&c.text).color(color))
                                                .wrap()
                                                .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if resp.clicked() {
                                        pick = Some(node.clone());
                                    }
                                }
                                None => {
                                    ui.add(
                                        egui::Label::new(RichText::new(&c.text).color(color))
                                            .wrap(),
                                    );
                                }
                            }
                        });
                    }
                });
        });
    // Draggable horizontal splitter between the AI review section and the schematic canvas.
    let (split_rect, split_resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::drag());
    let active = split_resp.hovered() || split_resp.dragged();
    if active {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if split_resp.dragged() {
        state.ai_summary_h = (state.ai_summary_h + split_resp.drag_delta().y).clamp(64.0, limit);
    }
    let line_y = split_rect.center().y.round();
    let line_color = if active {
        theme::accent()
    } else {
        theme::border()
    };
    ui.painter().line_segment(
        [
            egui::pos2(split_rect.left(), line_y),
            egui::pos2(split_rect.right(), line_y),
        ],
        egui::Stroke::new(if active { 2.0 } else { 1.0 }, line_color),
    );
    if let Some(md) = copy_md {
        ui.ctx().copy_text(md);
        state.ai.copied_until = Some(now + 2.0);
    }
    if let Some(id) = pick {
        state.select_symbol(&id);
        state.reveal_pending = Some(LayoutKey::Symbol(id));
    }
}

fn verdict_strip(ui: &mut egui::Ui, state: &mut BlastRadiusState) {
    let t = &i18n::t().windows;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), VERDICT_H), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::bg_window());
    border_below(ui, rect);
    let Some(v) = state.graph.as_ref().map(|g| g.verdict.clone()) else {
        return;
    };
    let active = state.filter.verdict;
    let mut clicked = None;
    let inner = egui::UiBuilder::new()
        .max_rect(rect.shrink2(vec2(10.0, 0.0)))
        .layout(Layout::left_to_right(Align::Center));
    ui.scope_builder(inner, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            RichText::new((t.blast_v_modified)(v.modified_count))
                .monospace()
                .color(theme::text()),
        );
        let mut count = |ui: &mut egui::Ui, text: String, n: usize, filter, color| {
            ui.label(
                RichText::new("\u{b7}")
                    .monospace()
                    .color(theme::text_muted()),
            );
            let on = active == filter;
            let color = if n == 0 { theme::text_muted() } else { color };
            let mut rt = RichText::new(format!("[{text}]")).monospace().color(color);
            if on {
                rt = rt.strong().underline();
            }
            let sense = if n == 0 {
                Sense::hover()
            } else {
                Sense::click()
            };
            let resp = ui
                .add(egui::Label::new(rt).sense(sense))
                .on_hover_text(t.blast_v_filter_tip);
            if n > 0
                && resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            {
                clicked = Some(filter);
            }
        };
        count(
            ui,
            (t.blast_v_signature)(v.signature_breaks),
            v.signature_breaks,
            VerdictFilter::SignatureBreaks,
            theme::danger(),
        );
        count(
            ui,
            (t.blast_v_deleted)(v.deleted_with_refs, v.deleted_live_refs),
            v.deleted_with_refs,
            VerdictFilter::DeletedWithRefs,
            theme::danger(),
        );
        count(
            ui,
            (t.blast_v_refs)(v.reference_count, v.reference_files),
            v.reference_count,
            VerdictFilter::References,
            theme::warn(),
        );
        count(
            ui,
            (t.blast_v_untested)(v.untested_count),
            v.untested_count,
            VerdictFilter::Untested,
            theme::warn(),
        );
        if v.collapsed_noise_files > 0 {
            ui.label(
                RichText::new((t.blast_v_noise)(v.collapsed_noise_files))
                    .monospace()
                    .color(theme::text_muted()),
            );
        }
    });
    if let Some(f) = clicked {
        state.toggle_verdict(f);
    }
}

#[cfg(test)]
mod tests;
