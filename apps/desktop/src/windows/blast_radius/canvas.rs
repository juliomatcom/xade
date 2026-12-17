//! The schematic canvas: paints a `SchematicLayout` with plain painter calls and handles pan,
//! zoom, selection and the keyboard. Colors come from the theme only.

use std::collections::BTreeSet;

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Key, Modifiers, Painter, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind,
};

use super::{BlastAction, BlastRadiusState, Selection, ShowOpts};
use crate::i18n;
use crate::settings::theme;
use crate::workspace::blast_radius::ai::{AiOverlay, RefStatus, Risk};
use crate::workspace::blast_radius::layout::{
    LayoutEdge, LayoutKey, LayoutNode, LayoutNodeKind, SchematicLayout,
};
use crate::workspace::blast_radius::{BlastGraph, ChangeKind, NodeRole, RefConfidence, SymbolNode};

const ZERO: CornerRadius = CornerRadius::ZERO;
const EDGE_HIT: f32 = 6.0;
const GRID: f32 = 20.0;
/// Text and detail below this zoom make noise: only plates and edges are drawn.
const DETAIL_ZOOM: f32 = 0.55;
/// How much of its color an unrelated plate or edge keeps while something is in focus.
const DIMMED: f32 = 0.25;
/// How much of its color a reference the AI review called noise keeps.
const NOISE_ALPHA: f32 = 0.4;
const CHURN_BAR: egui::Vec2 = vec2(40.0, 4.0);

/// Layout space to screen space.
struct Xf {
    origin: Pos2,
    pan: egui::Vec2,
    zoom: f32,
}

impl Xf {
    fn p(&self, p: Pos2) -> Pos2 {
        self.origin + self.pan + p.to_vec2() * self.zoom
    }

    fn r(&self, r: Rect) -> Rect {
        Rect::from_min_max(self.p(r.min), self.p(r.max))
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    state: &mut BlastRadiusState,
    rect: Rect,
    opts: &ShowOpts,
) -> Option<BlastAction> {
    let t = &i18n::t().windows;
    ui.painter().rect_filled(rect, ZERO, theme::bg_app());
    let (Some(graph), Some(layout)) = (state.graph.take(), state.layout.take()) else {
        let (text, color) = if state.loading {
            (t.blast_loading.to_string(), theme::text_muted())
        } else if let Some(e) = &state.error {
            (super::error_text(e), theme::danger())
        } else {
            (t.blast_idle.to_string(), theme::text_muted())
        };
        message(ui, rect, &text, color);
        return escape_closes(ui, opts);
    };
    let overlay = state.ai.overlay.take();
    let out = if layout.nodes.is_empty() {
        let any_filter = state.filter.hide_tests
            || !state.filter.query.trim().is_empty()
            || state.filter.verdict != super::VerdictFilter::All;
        let text = if any_filter {
            t.blast_no_match
        } else {
            t.blast_empty
        };
        message(ui, rect, text, theme::text_muted());
        escape_closes(ui, opts)
    } else {
        draw(ui, state, rect, &graph, &layout, opts, overlay.as_ref())
    };
    if state.loading {
        ui.painter().text(
            rect.left_top() + vec2(10.0, 8.0),
            Align2::LEFT_TOP,
            t.blast_loading,
            FontId::monospace(11.0),
            theme::text_muted(),
        );
    }
    state.ai.overlay = overlay;
    state.graph = Some(graph);
    state.layout = Some(layout);
    out
}

fn message(ui: &egui::Ui, rect: Rect, text: &str, color: Color32) {
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(13.0),
        color,
    );
}

/// True unless a modal above this canvas (a dialog over the Git window) owns the keyboard.
fn no_modal_above(ui: &egui::Ui) -> bool {
    ui.ctx()
        .memory(|m| m.top_modal_layer())
        .is_none_or(|layer| layer == ui.layer_id())
}

/// `Esc` on a canvas with nothing to select closes the host's modal.
fn escape_closes(ui: &egui::Ui, opts: &ShowOpts) -> Option<BlastAction> {
    let pressed = opts.esc_closes
        && no_modal_above(ui)
        && !ui.ctx().egui_wants_keyboard_input()
        && ui.input(|i| i.key_pressed(Key::Escape));
    pressed.then_some(BlastAction::Close)
}

fn draw(
    ui: &mut egui::Ui,
    state: &mut BlastRadiusState,
    rect: Rect,
    graph: &BlastGraph,
    layout: &SchematicLayout,
    opts: &ShowOpts,
    overlay: Option<&AiOverlay>,
) -> Option<BlastAction> {
    let mut action = None;
    if let Some(key) = state.reveal_pending.clone() {
        if layout.nodes.iter().any(|n| n.key == key) {
            reveal(state, layout, &key, rect);
            state.reveal_pending = None;
        }
    }
    if state.fit_pending {
        state.fit_bounds(layout.bounds.size(), rect.size());
        state.fit_pending = false;
    }
    let id = ui.make_persistent_id("blast_canvas");
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    // The zoom bar's own area, registered after the canvas so it is on top: a click or drag in
    // its gaps neither deselects a plate nor starts a pan.
    ui.interact(zoom_hud_rect(rect), id.with("hud"), Sense::click_and_drag());
    if state.focus_pending {
        resp.request_focus();
        state.focus_pending = false;
    }
    if resp.dragged() {
        state.pan += resp.drag_delta();
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if ui.rect_contains_pointer(rect) {
        let (scroll, zoom, ctrl_or_cmd, ptr) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.modifiers.ctrl || i.modifiers.command,
                i.pointer.hover_pos().or_else(|| i.pointer.latest_pos()),
            )
        });
        let anchor = ptr.map_or(rect.size() * 0.5, |p| p - rect.min);
        if (zoom - 1.0).abs() > 1e-4 {
            // Trackpad pinch-to-zoom or egui-synthesized Ctrl/Cmd + scroll.
            state.zoom_at(anchor, zoom.powf(1.5));
            ui.ctx().request_repaint();
        } else if ctrl_or_cmd && scroll.y.abs() > 1e-3 {
            // Direct Ctrl/Cmd + scroll fallback on Linux compositors that don't emit zoom_delta.
            state.zoom_at(anchor, (scroll.y * 0.008).exp());
            ui.ctx().request_repaint();
        } else if scroll != egui::Vec2::ZERO {
            // Two-finger trackpad swipe (X + Y) or mouse wheel pans directly.
            state.pan += scroll * 1.5;
            ui.ctx().request_repaint();
        }
    }

    let xf = Xf {
        origin: rect.min,
        pan: state.pan,
        zoom: state.zoom,
    };
    let hover = resp
        .hover_pos()
        .filter(|_| resp.hovered() && !resp.dragged())
        .and_then(|p| hit(&xf, layout, p));
    if hover.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if let Some(Selection::Node(LayoutKey::Symbol(id))) = &hover {
        if let Some(note) = overlay
            .and_then(|o| o.reference(id))
            .filter(|n| n.status == RefStatus::FalsePositive && !n.how.is_empty())
        {
            resp.clone().on_hover_text(&note.how);
        }
    }
    if resp.clicked() {
        resp.request_focus();
        state.selection = match &hover {
            Some(Selection::Node(key)) => Some(click_node(state, layout, key)),
            other => other.clone(),
        };
    }
    if resp.double_clicked() {
        if let Some(Selection::Node(LayoutKey::Symbol(sym))) = &hover {
            let opens = graph
                .nodes
                .get(sym)
                .is_some_and(|n| n.change != Some(ChangeKind::Deleted));
            if opens {
                action = Some(BlastAction::OpenEditor {
                    path: graph.repo_root.join(&sym.path),
                    line: sym.start_line,
                });
            }
        }
    }

    if resp.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: false,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
    }
    // Only a focused canvas takes keys, and never under a modal that is above it.
    if resp.has_focus() && no_modal_above(ui) {
        let (next, prev) = ui.input_mut(|i| {
            let next = i.consume_key(Modifiers::NONE, Key::Tab)
                | i.consume_key(Modifiers::NONE, Key::ArrowDown);
            let prev = i.consume_key(Modifiers::SHIFT, Key::Tab)
                | i.consume_key(Modifiers::NONE, Key::ArrowUp);
            (next, prev)
        });
        if next || prev {
            if let Some(key) = state.cycle_in(layout, next && !prev) {
                reveal(state, layout, &key, rect);
            }
        } else if (state.selection.is_some() || state.ai.running || opts.esc_closes)
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            // Esc clears the selection first, then stops a running AI review, then closes the
            // host; it is left alone when it would do none of those.
            if state.selection.take().is_none() {
                if state.ai.running {
                    state.cancel_ai();
                } else {
                    action = Some(BlastAction::Close);
                }
            }
        }
    }

    let xf = Xf {
        origin: rect.min,
        pan: state.pan,
        zoom: state.zoom,
    };
    let focus = hover.clone().or_else(|| state.selection.clone());
    let (near_nodes, near_edges) = neighborhood(layout, focus.as_ref());
    let dim = ui.ctx().animate_value_with_time(
        id.with("dim"),
        if focus.is_some() { 1.0 } else { 0.0 },
        0.12,
    );
    let alpha = |related: bool| {
        if related {
            1.0
        } else {
            1.0 - (1.0 - DIMMED) * dim
        }
    };

    let painter = ui.painter_at(rect);
    paint_grid(&painter, rect, &xf);
    let cull_rect = rect.expand(40.0);
    for b in &layout.brackets {
        if !xf.r(b.rect).intersects(cull_rect) {
            continue;
        }
        paint_bracket(&painter, &xf, b.rect, &b.path, 1.0 - 0.5 * dim);
    }
    // Count edges sharing each trunk (same target + lane x) so junctions draw cleanly and each
    // target port gets a single arrowhead.
    let mut trunk_counts: std::collections::BTreeMap<(&LayoutKey, u32), usize> =
        std::collections::BTreeMap::new();
    for e in &layout.edges {
        if let Some(trunk) = trunk_of(e) {
            *trunk_counts.entry((&e.to, trunk.x.to_bits())).or_default() += 1;
        }
    }
    let calm = if focus.is_none() && layout.edges.len() > 24 {
        0.48
    } else {
        1.0
    };
    let is_noise = |e: &LayoutEdge| {
        matches!(&e.from, LayoutKey::Symbol(id)
            if overlay.is_some_and(|o| o.is_false_positive(id)))
    };
    // Quiet edges first, so the focused ones end up on top.
    for related in [false, true] {
        // Each target port gets one arrowhead; a firm edge (solid, not struck through as noise)
        // owns it over a dashed or noisy one, and the focused edges are weighed on their own.
        let mut owner: std::collections::BTreeMap<(&LayoutKey, i8), (bool, usize)> =
            std::collections::BTreeMap::new();
        for (i, e) in layout.edges.iter().enumerate() {
            if near_edges.contains(&i) != related || !edge_intersects(&xf, e, cull_rect) {
                continue;
            }
            let firm = !is_noise(e) && e.confidence != RefConfidence::Low;
            let slot = owner
                .entry((&e.to, e.arrow_dir.x as i8))
                .or_insert((firm, i));
            if firm && !slot.0 {
                *slot = (true, i);
            }
        }
        for (i, e) in layout.edges.iter().enumerate() {
            if near_edges.contains(&i) != related {
                continue;
            }
            if !edge_intersects(&xf, e, cull_rect) {
                continue;
            }
            let selected = state.selection == Some(Selection::Edge(i));
            let noise = is_noise(e);
            let is_bundled = trunk_of(e).is_some_and(|trunk| {
                trunk_counts
                    .get(&(&e.to, trunk.x.to_bits()))
                    .copied()
                    .unwrap_or(0)
                    > 1
            });
            let draw_arrow = owner
                .get(&(&e.to, e.arrow_dir.x as i8))
                .is_some_and(|(_, owner)| *owner == i);
            let edge_alpha = alpha(related)
                * if related { 1.0 } else { calm }
                * if noise { NOISE_ALPHA } else { 1.0 };
            paint_edge(
                &painter,
                &xf,
                e,
                graph,
                related && focus.is_some(),
                selected,
                edge_alpha,
                is_bundled,
                draw_arrow,
            );
            // What the caller now experiences, only while the edge is looked at.
            if related && focus.is_some() {
                if let Some(how) = edge_how(overlay, e) {
                    paint_edge_label(&painter, &xf, e, how);
                }
            }
        }
    }
    for n in &layout.nodes {
        if !xf.r(n.rect).intersects(cull_rect) {
            continue;
        }
        let selected = state.selection == Some(Selection::Node(n.key.clone()));
        let hovered = hover == Some(Selection::Node(n.key.clone()));
        paint_node(
            &painter,
            &xf,
            n,
            selected,
            hovered,
            alpha(near_nodes.contains(&n.key) || focus.is_none()),
            node_ai(overlay, n),
        );
    }
    paint_zoom_hud(ui, rect, state);
    action
}

/// The corner where an edge turns onto its target's vertical trunk: the second point of a plain
/// route, the fourth of one that runs along a rail. Callers of one target share its x.
fn trunk_of(e: &LayoutEdge) -> Option<Pos2> {
    e.points
        .len()
        .checked_sub(3)
        .and_then(|i| e.points.get(i))
        .copied()
}

/// Fast screen-space bounding-box cull for an orthogonal edge.
fn edge_intersects(xf: &Xf, e: &LayoutEdge, view: Rect) -> bool {
    let mut min = Pos2::new(f32::INFINITY, f32::INFINITY);
    let mut max = Pos2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
    for p in &e.points {
        let s = xf.p(*p);
        min.x = min.x.min(s.x);
        min.y = min.y.min(s.y);
        max.x = max.x.max(s.x);
        max.y = max.y.max(s.y);
    }
    min.x.is_finite() && Rect::from_min_max(min, max).expand(8.0).intersects(view)
}

/// Floating zoom & Fit controls anchored in the top-right corner of the schematic canvas.
/// Where the zoom bar sits in the canvas's top-right corner.
fn zoom_hud_rect(canvas_rect: Rect) -> Rect {
    Rect::from_min_max(
        pos2(
            (canvas_rect.right() - 232.0).max(canvas_rect.left() + 8.0),
            canvas_rect.top() + 8.0,
        ),
        pos2(canvas_rect.right() - 8.0, canvas_rect.top() + 38.0),
    )
}

fn paint_zoom_hud(ui: &mut egui::Ui, canvas_rect: Rect, state: &mut BlastRadiusState) {
    let t = &i18n::t().windows;
    let center = canvas_rect.size() * 0.5;
    let hud_rect = zoom_hud_rect(canvas_rect);
    let inner = egui::UiBuilder::new()
        .max_rect(hud_rect)
        .layout(egui::Layout::right_to_left(egui::Align::Center));
    ui.scope_builder(inner, |ui| {
        egui::Frame::new()
            .fill(theme::bg_raised().gamma_multiply(0.82))
            .stroke(Stroke::new(1.0, theme::border().gamma_multiply(0.85)))
            .corner_radius(ZERO)
            .inner_margin(egui::Margin::symmetric(4, 3))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if ui
                    .add(egui::Button::new(t.blast_fit))
                    .on_hover_text(t.blast_fit_tip)
                    .clicked()
                {
                    state.fit_pending = true;
                }
                ui.add_space(6.0);
                if ui
                    .add(egui::Button::new("+"))
                    .on_hover_text(t.blast_zoom_in)
                    .clicked()
                {
                    state.zoom_at(center, 1.25);
                }
                let pct = format!("{}%", (state.zoom * 100.0).round() as i32);
                if ui
                    .add(egui::Button::new(
                        egui::RichText::new(pct)
                            .small()
                            .monospace()
                            .color(theme::text_muted()),
                    ))
                    .on_hover_text(t.blast_zoom_reset)
                    .clicked()
                {
                    let factor = 1.0 / state.zoom.max(super::MIN_ZOOM);
                    state.zoom_at(center, factor);
                }
                if ui
                    .add(egui::Button::new("\u{2212}"))
                    .on_hover_text(t.blast_zoom_out)
                    .clicked()
                {
                    state.zoom_at(center, 1.0 / 1.25);
                }
            });
    });
}

/// Clicking a folded file opens it and selects its first symbol.
fn click_node(
    state: &mut BlastRadiusState,
    layout: &SchematicLayout,
    key: &LayoutKey,
) -> Selection {
    let group = layout.nodes.iter().find(|n| &n.key == key);
    if let Some(LayoutNode {
        kind: LayoutNodeKind::FileGroup { path, members, .. },
        ..
    }) = group
    {
        state.filter.collapsed_files.remove(path);
        state.filter.expanded_files.insert(path.clone());
        if let Some(first) = members.first() {
            return Selection::Node(LayoutKey::Symbol(first.clone()));
        }
    }
    Selection::Node(key.clone())
}

/// Pans so the plate is on screen when it is not.
fn reveal(state: &mut BlastRadiusState, layout: &SchematicLayout, key: &LayoutKey, view: Rect) {
    let Some(n) = layout.nodes.iter().find(|n| &n.key == key) else {
        return;
    };
    let z = state.zoom;
    let screen = Rect::from_min_max(
        (state.pan + n.rect.min.to_vec2() * z).to_pos2(),
        (state.pan + n.rect.max.to_vec2() * z).to_pos2(),
    );
    let visible = Rect::from_min_size(Pos2::ZERO, view.size()).shrink(16.0);
    if !visible.contains_rect(screen) {
        state.pan = view.size() / 2.0 - n.rect.center().to_vec2() * z;
    }
}

/// The plate or edge under `p`: plates win over the edges passing behind them.
fn hit(xf: &Xf, layout: &SchematicLayout, p: Pos2) -> Option<Selection> {
    if let Some(n) = layout.nodes.iter().find(|n| xf.r(n.rect).contains(p)) {
        return Some(Selection::Node(n.key.clone()));
    }
    layout
        .edges
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let d = e
                .points
                .windows(2)
                .map(|w| dist_to_segment(p, xf.p(w[0]), xf.p(w[1])))
                .fold(f32::MAX, f32::min);
            (d <= EDGE_HIT).then_some((i, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| Selection::Edge(i))
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 == 0.0 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// The focused plate or edge with the edges touching it and the plates at their ends.
fn neighborhood<'a>(
    layout: &'a SchematicLayout,
    focus: Option<&Selection>,
) -> (BTreeSet<&'a LayoutKey>, BTreeSet<usize>) {
    let (mut nodes, mut edges) = (BTreeSet::new(), BTreeSet::new());
    match focus {
        None => {}
        Some(Selection::Node(k)) => {
            for (i, e) in layout.edges.iter().enumerate() {
                if &e.from == k || &e.to == k {
                    edges.insert(i);
                    nodes.insert(&e.from);
                    nodes.insert(&e.to);
                }
            }
            if let Some(n) = layout.nodes.iter().find(|n| &n.key == k) {
                nodes.insert(&n.key);
            }
        }
        Some(Selection::Edge(i)) => {
            if let Some(e) = layout.edges.get(*i) {
                edges.insert(*i);
                nodes.insert(&e.from);
                nodes.insert(&e.to);
            }
        }
    }
    (nodes, edges)
}

fn paint_grid(painter: &Painter, rect: Rect, xf: &Xf) {
    let step = GRID * xf.zoom;
    if step < 7.0 {
        return;
    }
    let color = theme::border().gamma_multiply(0.35);
    let start = rect.min + xf.pan;
    let x0 = rect.min.x + (start.x - rect.min.x).rem_euclid(step);
    let y0 = rect.min.y + (start.y - rect.min.y).rem_euclid(step);
    let mut y = y0;
    while y < rect.max.y {
        let mut x = x0;
        while x < rect.max.x {
            painter.rect_filled(
                Rect::from_min_size(pos2(x.round(), y.round()), vec2(1.0, 1.0)),
                ZERO,
                color,
            );
            x += step;
        }
        y += step;
    }
}

fn paint_bracket(painter: &Painter, xf: &Xf, rect: Rect, path: &str, alpha: f32) {
    let r = xf.r(rect);
    let color = theme::border().gamma_multiply(0.7 * alpha);
    // The outer file container is visibly rounded; the plates inside stay square.
    let radius = CornerRadius::same((10.0 * xf.zoom).clamp(4.0, 14.0).round() as u8);
    painter.rect_stroke(r, radius, Stroke::new(1.0, color), StrokeKind::Inside);
    if xf.zoom >= DETAIL_ZOOM {
        painter
            .with_clip_rect(r.intersect(painter.clip_rect()))
            .text(
                r.min + vec2(6.0, 4.0) * xf.zoom,
                Align2::LEFT_TOP,
                path,
                FontId::monospace(10.0 * xf.zoom),
                theme::text_muted().gamma_multiply(alpha),
            );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_edge(
    painter: &Painter,
    xf: &Xf,
    e: &LayoutEdge,
    graph: &BlastGraph,
    focused: bool,
    selected: bool,
    alpha: f32,
    bundled: bool,
    draw_arrow: bool,
) {
    let from_reference = matches!(&e.from, LayoutKey::Symbol(id)
        if graph.nodes.get(id).is_some_and(|n| n.role == NodeRole::Reference));
    let (width, color) = if selected {
        (1.5, theme::accent())
    } else if focused {
        (
            1.5,
            if from_reference {
                theme::warn()
            } else {
                theme::accent()
            },
        )
    } else {
        (1.0, theme::border_strong())
    };
    let ink = color.gamma_multiply(alpha);
    let stroke = Stroke::new(width, ink);
    let pts: Vec<Pos2> = e.points.iter().map(|p| xf.p(*p)).collect();
    if e.confidence == RefConfidence::Low {
        painter.extend(Shape::dashed_line(&pts, stroke, 4.0, 3.0));
    } else {
        painter.add(Shape::line(pts.clone(), stroke));
    }
    // Crisp square junction dot where a caller's stub meets its target's shared vertical trunk.
    if bundled {
        if let Some(&j) = pts.len().checked_sub(3).and_then(|i| pts.get(i)) {
            let sz = (3.5 * xf.zoom.clamp(0.6, 1.3)).round().max(2.0);
            painter.rect_filled(Rect::from_center_size(j, vec2(sz, sz)), ZERO, ink);
        }
    }
    if draw_arrow {
        if let Some(tip) = pts.last() {
            let d = e.arrow_dir;
            let n = vec2(-d.y, d.x);
            let back = *tip - d * 5.0 * xf.zoom.clamp(0.5, 1.4);
            let w = 3.5 * xf.zoom.clamp(0.5, 1.4);
            painter.line_segment([*tip, back + n * w], stroke);
            painter.line_segment([*tip, back - n * w], stroke);
        }
    }
}

/// What an AI review says about one plate.
#[derive(Clone, Copy, Default)]
struct NodeAi {
    risk: Option<Risk>,
    /// A reference the review called a false positive.
    noise: bool,
}

fn node_ai(overlay: Option<&AiOverlay>, n: &LayoutNode) -> NodeAi {
    let Some(o) = overlay else {
        return NodeAi::default();
    };
    match &n.kind {
        LayoutNodeKind::Symbol(s) => NodeAi {
            risk: o.symbol(&s.id).map(|n| n.risk),
            noise: o.is_false_positive(&s.id),
        },
        LayoutNodeKind::FileGroup { members, .. } => NodeAi {
            risk: members
                .iter()
                .filter_map(|m| o.symbol(m))
                .map(|n| n.risk)
                .max(),
            noise: false,
        },
    }
}

/// The plate's left bar: its deterministic color, or with an AI risk three steps filled from the
/// bottom (high 3 of 3 in `danger`, medium 2 in `warn`, low 1 in muted). The `SIG` / `DEL` tags
/// are drawn apart from it and never depend on the risk.
fn paint_bar(painter: &Painter, r: Rect, z: f32, base: Color32, risk: Option<Risk>, alpha: f32) {
    let width = (2.0 * z).max(1.0);
    let c = |col: Color32| col.gamma_multiply(alpha);
    let Some(risk) = risk else {
        painter.rect_filled(
            Rect::from_min_size(r.min, vec2(width, r.height())),
            ZERO,
            c(base),
        );
        return;
    };
    let (steps, color) = match risk {
        Risk::High => (3, theme::danger()),
        Risk::Medium => (2, theme::warn()),
        Risk::Low => (1, theme::text_muted()),
    };
    let third = r.height() / 3.0;
    for i in 0..3 {
        let bottom = r.bottom() - third * i as f32;
        let seg = Rect::from_min_max(
            pos2(r.left(), bottom - third),
            pos2(r.left() + width, bottom),
        );
        painter.rect_filled(
            seg,
            ZERO,
            c(if i < steps { color } else { theme::border() }),
        );
    }
}

/// What the caller of an `affected` reference now experiences, for the edge from it.
fn edge_how<'a>(overlay: Option<&'a AiOverlay>, e: &LayoutEdge) -> Option<&'a str> {
    let LayoutKey::Symbol(id) = &e.from else {
        return None;
    };
    overlay?
        .reference(id)
        .filter(|n| n.status == RefStatus::Affected && !n.how.is_empty())
        .map(|n| n.how.as_str())
}

fn paint_edge_label(painter: &Painter, xf: &Xf, e: &LayoutEdge, text: &str) {
    // A rail edge is labelled on its rail, a plain one between its ends.
    let ends = match e.points.as_slice() {
        [_, _, a, b, _, _] => Some((a, b)),
        [first, .., last] => Some((first, last)),
        _ => None,
    };
    let Some((first, last)) = ends else {
        return;
    };
    let mid = xf.p(first.lerp(*last, 0.5));
    let span = ((last.x - first.x).abs() * xf.zoom - 16.0).max(72.0);
    let galley = painter.layout(
        text.to_string(),
        FontId::proportional(11.0 * xf.zoom.clamp(0.8, 1.2)),
        theme::text(),
        span,
    );
    let size = galley.size() + vec2(8.0, 4.0);
    let center = pos2(mid.x, mid.y - size.y * 0.5 - 6.0);
    let rect = Rect::from_center_size(center, size);
    painter.rect_filled(rect, ZERO, theme::bg_raised());
    painter.rect_stroke(
        rect,
        ZERO,
        Stroke::new(1.0, theme::border_strong()),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + vec2(4.0, 2.0), galley, theme::text());
}

/// A square outlined tag whose top right corner is `corner`; returns its width.
fn paint_tag(painter: &Painter, corner: Pos2, label: &str, color: Color32, z: f32) -> f32 {
    let galley = painter.layout_no_wrap(label.to_string(), FontId::monospace(9.0 * z), color);
    let size = galley.size() + vec2(8.0, 2.0) * z;
    let rect = Rect::from_min_size(pos2(corner.x - size.x, corner.y), size);
    painter.rect_stroke(rect, ZERO, Stroke::new(1.0, color), StrokeKind::Inside);
    painter.galley(rect.min + vec2(4.0, 1.0) * z, galley, color);
    size.x
}

fn paint_node(
    painter: &Painter,
    xf: &Xf,
    n: &LayoutNode,
    selected: bool,
    hovered: bool,
    alpha: f32,
    ai: NodeAi,
) {
    let r = xf.r(n.rect);
    let z = xf.zoom;
    let alpha = if ai.noise { alpha * NOISE_ALPHA } else { alpha };
    let c = |col: Color32| col.gamma_multiply(alpha);
    let (bar, deleted) = match &n.kind {
        LayoutNodeKind::FileGroup { .. } => (theme::text_muted(), false),
        LayoutNodeKind::Symbol(s) => match (s.role, s.change) {
            (NodeRole::Modified, Some(ChangeKind::Signature)) => (theme::danger(), false),
            (NodeRole::Modified, Some(ChangeKind::Deleted)) => (theme::danger(), true),
            (NodeRole::Modified, _) => (theme::ok(), false),
            (NodeRole::Reference, _) => (theme::warn(), false),
            (NodeRole::Test, _) => (theme::text_muted(), false),
        },
    };
    let fill = if hovered {
        theme::bg_hover()
    } else {
        theme::bg_raised()
    };
    painter.rect_filled(r, ZERO, c(fill));
    if selected {
        painter.rect_stroke(
            r,
            ZERO,
            Stroke::new(1.5, c(theme::accent())),
            StrokeKind::Inside,
        );
    } else if deleted {
        let stroke = Stroke::new(1.0, c(theme::danger()));
        let ring = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        painter.extend(Shape::dashed_line(&ring, stroke, 4.0, 3.0));
    } else {
        painter.rect_stroke(
            r,
            ZERO,
            Stroke::new(1.0, c(theme::border())),
            StrokeKind::Inside,
        );
    }
    paint_bar(painter, r, z, bar, ai.risk, alpha);
    let w = &i18n::t().windows;
    let pad = 10.0 * z;
    let clip_all = r.shrink(1.0).intersect(painter.clip_rect());
    let mono = FontId::monospace((12.0 * z).max(9.0));
    let small = FontId::monospace((10.0 * z).max(8.0));
    if z < DETAIL_ZOOM {
        let title = match &n.kind {
            LayoutNodeKind::FileGroup { path, .. } => path.as_str(),
            LayoutNodeKind::Symbol(s) => s.id.symbol.as_str(),
        };
        painter.with_clip_rect(clip_all).text(
            pos2(r.min.x + pad, r.center().y),
            Align2::LEFT_CENTER,
            title,
            mono,
            c(theme::text()),
        );
        return;
    }
    match &n.kind {
        LayoutNodeKind::FileGroup {
            path,
            symbol_count,
            added,
            removed,
            ..
        } => {
            let text_clip = Rect::from_min_max(
                clip_all.min,
                pos2(
                    (clip_all.max.x - 6.0 * z).max(clip_all.min.x),
                    clip_all.max.y,
                ),
            );
            painter.with_clip_rect(text_clip).text(
                r.min + vec2(pad, 7.0 * z),
                Align2::LEFT_TOP,
                path,
                mono,
                c(theme::text()),
            );
            let count = painter.with_clip_rect(text_clip).text(
                r.min + vec2(pad, 27.0 * z),
                Align2::LEFT_TOP,
                (w.blast_group_symbols)(*symbol_count),
                small.clone(),
                c(theme::text_muted()),
            );
            churn_at(
                painter,
                r,
                count.right() + 8.0 * z,
                27.0 * z,
                *added,
                *removed,
                small,
                z,
                alpha,
            );
        }
        LayoutNodeKind::Symbol(s) => {
            paint_symbol_rows(painter, r, s, clip_all, mono, small, z, alpha, ai.noise)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_symbol_rows(
    painter: &Painter,
    r: Rect,
    s: &SymbolNode,
    clip_all: Rect,
    mono: FontId,
    small: FontId,
    z: f32,
    alpha: f32,
    noise: bool,
) {
    let w = &i18n::t().windows;
    let c = |col: Color32| col.gamma_multiply(alpha);
    let pad = 10.0 * z;
    let tag = match s.role {
        NodeRole::Modified => match s.change {
            Some(ChangeKind::Signature) => Some((w.blast_tag_sig, theme::danger())),
            Some(ChangeKind::Deleted) => Some((w.blast_tag_del, theme::danger())),
            Some(ChangeKind::Added) => Some((w.blast_tag_add, theme::ok())),
            _ => None,
        },
        _ => s.confidence.map(|conf| match conf {
            RefConfidence::Qualified => (w.blast_conf_import, theme::warn()),
            RefConfidence::NameOnly => (w.blast_conf_name, theme::text_muted()),
            RefConfidence::Low => (w.blast_conf_low, theme::text_muted()),
        }),
    };
    let tag_w = tag.map_or(0.0, |(label, color)| {
        paint_tag(
            &painter.with_clip_rect(clip_all),
            pos2(r.right() - 6.0 * z, r.top() + 6.0 * z),
            label,
            c(color),
            z,
        ) + 6.0 * z
    });
    let name_clip = Rect::from_min_max(
        clip_all.min,
        pos2(clip_all.max.x - tag_w - 4.0 * z, clip_all.max.y),
    );
    let name = painter.with_clip_rect(name_clip).text(
        r.min + vec2(pad, 7.0 * z),
        Align2::LEFT_TOP,
        &s.id.symbol,
        mono,
        c(if noise {
            theme::text_muted()
        } else {
            theme::text()
        }),
    );
    if noise {
        // A match the AI review called noise: struck through, never removed.
        painter.with_clip_rect(name_clip).line_segment(
            [name.left_center(), name.right_center()],
            Stroke::new(1.0, c(theme::text_muted())),
        );
    }
    painter.with_clip_rect(clip_all).text(
        r.min + vec2(pad, 25.0 * z),
        Align2::LEFT_TOP,
        format!("{}:{}", s.id.path, s.id.start_line),
        small.clone(),
        c(theme::text_muted()),
    );
    if s.role == NodeRole::Modified {
        churn(painter, r, 41.0 * z, s.added, s.removed, small, z, alpha);
    } else if let Some(snippet) = &s.snippet {
        painter.with_clip_rect(clip_all).text(
            r.min + vec2(pad, 41.0 * z),
            Align2::LEFT_TOP,
            snippet,
            small,
            c(theme::text()),
        );
    }
}

/// `+N -M` and a two-segment bar, on the row `dy` below the plate's top.
#[allow(clippy::too_many_arguments)]
fn churn(
    painter: &Painter,
    r: Rect,
    dy: f32,
    added: usize,
    removed: usize,
    font: FontId,
    z: f32,
    alpha: f32,
) {
    churn_at(
        painter,
        r,
        r.left() + 10.0 * z,
        dy,
        added,
        removed,
        font,
        z,
        alpha,
    );
}

/// `+N -M` starting at `x` (clipped before the right-hand bar) and the two-segment churn bar.
#[allow(clippy::too_many_arguments)]
fn churn_at(
    painter: &Painter,
    r: Rect,
    x: f32,
    dy: f32,
    added: usize,
    removed: usize,
    font: FontId,
    z: f32,
    alpha: f32,
) {
    let c = |col: Color32| col.gamma_multiply(alpha);
    let clip = r.shrink(1.0).intersect(painter.clip_rect());
    let p = painter.with_clip_rect(clip);
    let total = (added + removed).max(1) as f32;
    let bar = Rect::from_min_size(
        pos2(
            r.right() - 8.0 * z - CHURN_BAR.x * z,
            r.top() + dy + 4.0 * z,
        ),
        CHURN_BAR * z,
    );
    let text_clip = Rect::from_min_max(
        clip.min,
        pos2((bar.left() - 6.0 * z).max(clip.min.x), clip.max.y),
    );
    let tp = painter.with_clip_rect(text_clip);
    let plus = tp.text(
        pos2(x, r.top() + dy),
        Align2::LEFT_TOP,
        format!("+{added}"),
        font.clone(),
        c(theme::ok()),
    );
    tp.text(
        pos2(plus.right() + 6.0 * z, r.top() + dy),
        Align2::LEFT_TOP,
        format!("-{removed}"),
        font,
        c(theme::danger()),
    );
    let green = (bar.width() * added as f32 / total).round();
    p.rect_filled(
        Rect::from_min_size(bar.min, vec2(green, bar.height())),
        ZERO,
        c(theme::ok()),
    );
    p.rect_filled(
        Rect::from_min_max(pos2(bar.min.x + green, bar.min.y), bar.max),
        ZERO,
        c(theme::danger()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_to_a_segment_clamps_at_its_ends() {
        let (a, b) = (pos2(0.0, 0.0), pos2(10.0, 0.0));
        assert_eq!(dist_to_segment(pos2(5.0, 3.0), a, b), 3.0);
        assert_eq!(dist_to_segment(pos2(-4.0, 3.0), a, b), 5.0);
        assert_eq!(dist_to_segment(pos2(1.0, 1.0), a, a), (2.0f32).sqrt());
    }

    #[test]
    fn pan_and_zoom_map_layout_points_to_the_screen() {
        let xf = Xf {
            origin: pos2(100.0, 50.0),
            pan: vec2(10.0, 5.0),
            zoom: 2.0,
        };
        assert_eq!(xf.p(pos2(3.0, 4.0)), pos2(116.0, 63.0));
        assert_eq!(
            xf.r(Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
            Rect::from_min_max(pos2(110.0, 55.0), pos2(112.0, 57.0))
        );
    }
}
