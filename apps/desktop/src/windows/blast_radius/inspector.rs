//! The inspector beside the schematic: what changed in the selected symbol, or where a reference
//! uses it, with the diff of the changed code and the actions to act on it.

use std::collections::BTreeMap;

use egui::{vec2, Align, Layout, RichText, Sense};

use super::{ask_prompt, BlastAction, BlastRadiusState, Selection, ShowOpts};
use crate::i18n;
use crate::settings::theme;
use crate::ui::controls;
use crate::workspace::blast_radius::ai::{AiOverlay, FeedbackKind, RefStatus};
use crate::workspace::blast_radius::layout::{LayoutKey, LayoutNodeKind, SchematicLayout};
use crate::workspace::blast_radius::{
    BlastGraph, ChangeKind, NodeId, NodeRole, RefConfidence, SymbolNode,
};
use crate::workspace::diff::modal::unified_body_marked;

const FOOTER_H: f32 = 36.0;

/// What the selection stands for.
struct Picked<'a> {
    /// The plate that was selected (or the source of the selected edge).
    node: &'a SymbolNode,
    /// The call site, for a reference or test.
    call: Option<(usize, &'a str, RefConfidence)>,
    /// The changed symbol to show the diff of.
    target: Option<&'a SymbolNode>,
}

pub use crate::workspace::blast_radius::symbol_diff;

fn kind_label(node: &SymbolNode) -> (&'static str, egui::Color32) {
    let t = &i18n::t().windows;
    match (node.role, node.change) {
        (NodeRole::Reference, _) => (t.blast_kind_reference, theme::warn()),
        (NodeRole::Test, _) => (t.blast_kind_test, theme::text_muted()),
        (_, Some(ChangeKind::Signature)) => (t.blast_kind_signature, theme::danger()),
        (_, Some(ChangeKind::Deleted)) => (t.blast_kind_deleted, theme::danger()),
        (_, Some(ChangeKind::Added)) => (t.blast_kind_added, theme::ok()),
        _ => (t.blast_kind_modified, theme::ok()),
    }
}

fn conf_label(c: RefConfidence) -> &'static str {
    let t = &i18n::t().windows;
    match c {
        RefConfidence::Qualified => t.blast_conf_import,
        RefConfidence::NameOnly => t.blast_conf_name,
        RefConfidence::Low => t.blast_conf_low,
    }
}

/// Resolves the selection against the graph.
fn pick<'a>(
    graph: &'a BlastGraph,
    layout: &'a SchematicLayout,
    selection: &Selection,
) -> Option<Picked<'a>> {
    let symbol = |k: &LayoutKey| match k {
        LayoutKey::Symbol(id) => graph.nodes.get(id),
        LayoutKey::FileGroup(_) => None,
    };
    match selection {
        Selection::Edge(i) => {
            let e = layout.edges.get(*i)?;
            let node = symbol(&e.from).or_else(|| symbol(&e.to))?;
            Some(Picked {
                node,
                call: e.call_line.map(|l| {
                    (
                        l,
                        e.call_snippet.as_deref().unwrap_or_default(),
                        e.confidence,
                    )
                }),
                target: symbol(&e.to),
            })
        }
        Selection::Node(k) => {
            let node = symbol(k)?;
            if node.role == NodeRole::Modified {
                return Some(Picked {
                    node,
                    call: None,
                    target: Some(node),
                });
            }
            let edge = graph.edges.iter().find(|e| e.from == node.id);
            Some(Picked {
                node,
                call: edge.and_then(|e| {
                    e.call_line.map(|l| {
                        (
                            l,
                            e.call_snippet.as_deref().unwrap_or_default(),
                            e.confidence,
                        )
                    })
                }),
                target: edge.and_then(|e| graph.nodes.get(&e.to)),
            })
        }
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    state: &mut BlastRadiusState,
    opts: &ShowOpts,
) -> Option<BlastAction> {
    ui.painter()
        .rect_filled(ui.max_rect(), 0.0, theme::bg_window());
    let (Some(graph), Some(layout)) = (state.graph.take(), state.layout.take()) else {
        return None;
    };
    let overlay = state.ai.overlay.take();
    let mut action = None;
    let mut mark_click: Option<(NodeId, usize)> = None;
    let mut select: Option<NodeId> = None;
    let mut edge_pick: Option<usize> = None;
    let full = ui.max_rect();
    let body = egui::Rect::from_min_max(full.min, egui::pos2(full.max.x, full.max.y - FOOTER_H));
    let footer = egui::Rect::from_min_max(egui::pos2(full.min.x, body.max.y), full.max);
    let picked = state
        .selection
        .as_ref()
        .and_then(|s| pick(&graph, &layout, s));

    ui.scope_builder(
        egui::UiBuilder::new().max_rect(body.shrink2(vec2(10.0, 8.0))),
        |ui| match (&state.selection, &picked) {
            (Some(Selection::Node(LayoutKey::FileGroup(path))), _) => {
                select = group_members(ui, &layout, path);
            }
            (_, Some(p)) => {
                let ai = AiView {
                    overlay: overlay.as_ref(),
                    mark: state.ai.mark.as_ref(),
                    scroll: state.ai.mark_scroll,
                };
                (select, edge_pick) = details(
                    ui,
                    &graph,
                    &layout,
                    p,
                    state.selection.as_ref(),
                    &ai,
                    &mut mark_click,
                );
            }
            _ => select = summary(ui, &graph, state.filter.hide_tests),
        },
    );
    // The scroll to a marked line happens once.
    state.ai.mark_scroll = false;
    if let Some(m) = mark_click {
        state.ai.mark = Some(m);
        state.ai.mark_scroll = true;
    }
    if let Some(id) = select {
        state.select_symbol_in(&layout, &id);
    }
    if let Some(i) = edge_pick {
        state.selection = Some(Selection::Edge(i));
    }

    ui.painter().hline(
        footer.x_range(),
        footer.top() + 0.5,
        egui::Stroke::new(1.0, theme::border()),
    );
    let inner = egui::UiBuilder::new()
        .max_rect(footer.shrink2(vec2(10.0, 4.0)))
        .layout(Layout::left_to_right(Align::Center));
    ui.scope_builder(inner, |ui| {
        action = footer_actions(ui, &graph, picked.as_ref(), opts, overlay.as_ref());
    });
    state.ai.overlay = overlay;
    state.graph = Some(graph);
    state.layout = Some(layout);
    action
}

fn footer_actions(
    ui: &mut egui::Ui,
    graph: &BlastGraph,
    picked: Option<&Picked<'_>>,
    opts: &ShowOpts,
    overlay: Option<&AiOverlay>,
) -> Option<BlastAction> {
    let t = &i18n::t().windows;
    let mut action = None;
    let target = picked.and_then(|p| p.target);
    let diff = target.and_then(|n| graph.file_diffs.get(&n.id.path));
    if ui
        .add_enabled(diff.is_some(), egui::Button::new(t.blast_expand_diff))
        .clicked()
    {
        if let (Some(n), Some(d)) = (target, diff) {
            action = Some(BlastAction::ExpandDiff {
                path: graph.repo_root.join(&n.id.path),
                diff: d.clone(),
            });
        }
    }
    // A reference opens at its call site, a changed symbol at its declaration.
    let open = picked.and_then(|p| match p.call {
        Some((line, _, _)) => Some((p.node.id.path.as_str(), line)),
        None => (p.node.change != Some(ChangeKind::Deleted))
            .then_some((p.node.id.path.as_str(), p.node.id.start_line)),
    });
    let label = open.map_or_else(
        || t.blast_open.to_string(),
        |(_, line)| (t.blast_open_line)(line),
    );
    if ui
        .add_enabled(open.is_some(), egui::Button::new(label))
        .clicked()
    {
        if let Some((path, line)) = open {
            action = Some(BlastAction::OpenEditor {
                path: graph.repo_root.join(path),
                line,
            });
        }
    }
    if let Some(chat) = &opts.chat_target_label {
        let prompt = target.and_then(|n| ask_prompt(graph, &n.id, overlay));
        if ui
            .add_enabled(
                prompt.is_some(),
                controls::secondary_button(t.blast_ask_chat),
            )
            .on_hover_text(chat)
            .clicked()
        {
            action = prompt.map(|prompt| BlastAction::AskInChat { prompt });
        }
    }
    action
}

/// The changed files, each a way into its first symbol.
fn summary(ui: &mut egui::Ui, graph: &BlastGraph, hide_tests: bool) -> Option<NodeId> {
    let t = &i18n::t().windows;
    ui.label(RichText::new(t.blast_insp_files).strong());
    ui.label(
        RichText::new(t.blast_insp_hint)
            .small()
            .color(theme::text_muted()),
    );
    ui.add_space(6.0);
    let mut files: BTreeMap<&str, (usize, usize, usize, &NodeId)> = BTreeMap::new();
    for n in graph
        .nodes
        .values()
        .filter(|n| n.role == NodeRole::Modified && (!hide_tests || !n.is_test))
    {
        let e = files.entry(n.id.path.as_str()).or_insert((0, 0, 0, &n.id));
        e.0 += 1;
        e.1 += n.added;
        e.2 += n.removed;
    }
    let mut picked = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (path, (count, added, removed, first)) in files {
                ui.horizontal(|ui| {
                    let resp = ui
                        .add(
                            egui::Label::new(RichText::new(path).monospace()).sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        picked = Some(first.clone());
                    }
                    ui.label(
                        RichText::new(format!("{count}"))
                            .small()
                            .monospace()
                            .color(theme::text_muted()),
                    );
                    ui.label(
                        RichText::new(format!("+{added}"))
                            .small()
                            .monospace()
                            .color(theme::ok()),
                    );
                    ui.label(
                        RichText::new(format!("\u{2212}{removed}"))
                            .small()
                            .monospace()
                            .color(theme::danger()),
                    );
                });
            }
        });
    picked
}

fn group_members(ui: &mut egui::Ui, layout: &SchematicLayout, path: &str) -> Option<NodeId> {
    ui.label(RichText::new(path).monospace().strong());
    ui.add_space(6.0);
    let members = layout.nodes.iter().find_map(|n| match &n.kind {
        LayoutNodeKind::FileGroup {
            path: p, members, ..
        } if p == path => Some(members),
        _ => None,
    });
    let mut picked = None;
    for id in members.into_iter().flatten() {
        let resp = ui
            .add(egui::Label::new(RichText::new(&id.symbol).monospace()).sense(Sense::click()))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            picked = Some(id.clone());
        }
    }
    picked
}

/// The AI review as the inspector reads it.
struct AiView<'a> {
    overlay: Option<&'a AiOverlay>,
    mark: Option<&'a (NodeId, usize)>,
    /// Bring the marked line into view this frame.
    scroll: bool,
}

/// What the caller now experiences, or why the match is noise.
fn ref_note(ui: &mut egui::Ui, note: &crate::workspace::blast_radius::ai::RefNote) {
    if note.how.is_empty() {
        return;
    }
    let color = match note.status {
        RefStatus::FalsePositive => theme::text_muted(),
        _ => theme::text(),
    };
    ui.label(RichText::new(&note.how).small().color(color));
}

/// The intent in plain words, then one row per finding: a tag and the text. A row with a line
/// marks that line in the diff below.
fn symbol_note(
    ui: &mut egui::Ui,
    id: &NodeId,
    note: &crate::workspace::blast_radius::ai::SymbolNote,
    mark_click: &mut Option<(NodeId, usize)>,
) {
    let t = &i18n::t().windows;
    if !note.intent.is_empty() {
        ui.label(RichText::new(&note.intent).color(theme::text()))
            .on_hover_text(t.blast_ai_not_sure);
    }
    for f in &note.feedback {
        let (label, color) = match f.kind {
            FeedbackKind::Bug => (t.blast_ai_tag_bug, theme::danger()),
            FeedbackKind::Risk => (t.blast_ai_tag_risk, theme::warn()),
            FeedbackKind::Check => (t.blast_ai_tag_check, theme::text_muted()),
        };
        ui.horizontal_wrapped(|ui| {
            tag(ui, label, color);
            let text = RichText::new(&f.text).small().color(theme::text());
            match f.line {
                Some(line) => {
                    let resp = ui
                        .add(egui::Label::new(text).sense(Sense::click()))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text((t.blast_ai_at_line)(line));
                    if resp.clicked() {
                        *mark_click = Some((id.clone(), line));
                    }
                }
                None => {
                    ui.label(text);
                }
            }
        });
    }
    if !note.intent.is_empty() || !note.feedback.is_empty() {
        ui.add_space(4.0);
    }
}

fn tag(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, color))
        .inner_margin(egui::Margin::symmetric(5, 0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).monospace().small().color(color));
        });
}

/// A selected plate or edge: its header, the call site if any, and the diff of what changed.
/// Returns a symbol or edge the user clicked in the lists.
fn details(
    ui: &mut egui::Ui,
    graph: &BlastGraph,
    layout: &SchematicLayout,
    p: &Picked<'_>,
    selection: Option<&Selection>,
    ai: &AiView<'_>,
    mark_click: &mut Option<(NodeId, usize)>,
) -> (Option<NodeId>, Option<usize>) {
    let t = &i18n::t().windows;
    let mut edge_pick = None;
    let (label, color) = kind_label(p.node);
    ui.horizontal(|ui| {
        tag(ui, label, color);
        ui.label(RichText::new(&p.node.id.symbol).monospace().strong());
    });
    ui.label(
        RichText::new(format!(
            "{}:{}-{}",
            p.node.id.path, p.node.id.start_line, p.node.end_line
        ))
        .small()
        .monospace()
        .color(theme::text_muted()),
    );
    if let Some((line, snippet, conf)) = p.call {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(t.blast_insp_call_site)
                    .small()
                    .color(theme::text_muted()),
            );
            tag(ui, conf_label(conf), theme::text_muted());
        });
        egui::Frame::new()
            .fill(theme::bg_terminal())
            .inner_margin(egui::Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("{}:{line}  {snippet}", p.node.id.path))
                        .monospace()
                        .small(),
                );
            });
    }
    if let Some(note) = ai.overlay.and_then(|o| o.reference(&p.node.id)) {
        ui.add_space(4.0);
        ref_note(ui, note);
    }
    if p.node.role != NodeRole::Modified {
        // Every changed symbol this reference uses; a click chooses which diff shows.
        let mine: Vec<(usize, &crate::workspace::blast_radius::layout::LayoutEdge)> = layout
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.from == LayoutKey::Symbol(p.node.id.clone()))
            .collect();
        if mine.len() > 1 {
            ui.add_space(4.0);
            ui.label(
                RichText::new(t.blast_insp_targets)
                    .small()
                    .color(theme::text_muted()),
            );
            for (i, e) in mine {
                let name = match &e.to {
                    LayoutKey::Symbol(id) => id.symbol.as_str(),
                    LayoutKey::FileGroup(path) => path.as_str(),
                };
                let on = selection == Some(&Selection::Edge(i));
                let text = RichText::new(name).monospace().small();
                let text = if on {
                    text.strong().color(theme::accent())
                } else {
                    text
                };
                if ui
                    .add(egui::Label::new(text).sense(Sense::click()))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    edge_pick = Some(i);
                }
            }
        }
    }
    ui.add_space(6.0);
    if let Some(target) = p.target {
        if target.id != p.node.id {
            ui.label(
                RichText::new(format!("{}  {}", target.id.symbol, kind_label(target).0))
                    .small()
                    .monospace()
                    .color(theme::text_muted()),
            );
        }
        if let Some(note) = ai.overlay.and_then(|o| o.symbol(&target.id)) {
            symbol_note(ui, &target.id, note, mark_click);
        }
        let mark = ai
            .mark
            .filter(|(id, _)| *id == target.id)
            .map(|(_, line)| *line);
        let sliced = graph
            .file_diffs
            .get(&target.id.path)
            .map(|d| symbol_diff(d, target))
            .filter(|d| !d.rows.is_empty());
        match sliced {
            Some(d) => unified_body_marked(ui, &d, mark, ai.scroll),
            None => {
                ui.label(
                    RichText::new(t.blast_insp_no_diff)
                        .small()
                        .color(theme::text_muted()),
                );
            }
        }
    }
    (None, edge_pick)
}
