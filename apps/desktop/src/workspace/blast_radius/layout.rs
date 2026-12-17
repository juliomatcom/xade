//! The schematic's deterministic geometry: three columns (`References | Modified | Tests`) of
//! plates in file brackets, joined by orthogonal bus edges. Pure: a graph and a filter in, rects
//! and polylines out, the same every time.

use std::collections::{BTreeMap, BTreeSet};

use egui::{pos2, vec2, Pos2, Rect, Vec2};

use super::model::*;

pub const PLATE_W: f32 = 240.0;
/// A changed symbol.
pub const MODIFIED_H: f32 = 56.0;
/// A collapsed file, or a reference or test without a call-site preview.
pub const COMPACT_H: f32 = 48.0;
/// A reference or test with its call-site preview.
pub const SNIPPET_H: f32 = 60.0;
/// The routing channel between two columns.
pub const CHANNEL: f32 = 120.0;
/// Changed symbols that call each other sit in sub-columns of the Modified column, callers left
/// of what they call; a deeper chain (or a cycle) is folded into the last one.
pub const MAX_MOD_LAYERS: usize = 6;
pub const PLATE_GAP: f32 = 14.0;
pub const BRACKET_GAP: f32 = 34.0;
/// Room above a bracket's first plate for the file name.
pub const BRACKET_HEADER: f32 = 22.0;
/// How far a bracket reaches around its plates, sideways and below.
pub const BRACKET_PAD: f32 = 8.0;
pub const MARGIN: f32 = 40.0;
/// Lanes keep this far from the plates of the columns beside them.
const LANE_INSET: f32 = 16.0;
/// Crossings over a touching span keep at least this far apart down the page.
const RAIL_STEP: f32 = 8.0;
/// The least room between two lanes; a channel widens before its lanes get closer.
const LANE_GAP: f32 = 8.0;
/// Two trunks share a lane only when this much clear space separates them down the page.
const TRUNK_GAP: f32 = 24.0;
/// How far a crossing keeps from the brackets of the columns it passes.
const CROSSING_CLEAR: f32 = 6.0;
/// Placement sweeps that pull changed plates level with their callers.
const SWEEPS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Column {
    Reference,
    Modified,
    Test,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerdictFilter {
    #[default]
    All,
    SignatureBreaks,
    DeletedWithRefs,
    Untested,
    References,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilterState {
    pub hide_tests: bool,
    /// Hide the references the AI review found to be noise (`noise`).
    pub hide_noise: bool,
    /// The references an AI review called false positives; set with its answer.
    pub noise: BTreeSet<NodeId>,
    pub verdict: VerdictFilter,
    /// Case-insensitive, matches a symbol or a path.
    pub query: String,
    /// Files opened although an auto-collapse would fold them.
    pub expanded_files: BTreeSet<String>,
    /// Files folded by hand.
    pub collapsed_files: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LayoutKey {
    Symbol(NodeId),
    FileGroup(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayoutNodeKind {
    Symbol(SymbolNode),
    /// A folded file: its changed symbols as one plate.
    FileGroup {
        path: String,
        symbol_count: usize,
        members: Vec<NodeId>,
        added: usize,
        removed: usize,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutNode {
    pub key: LayoutKey,
    pub column: Column,
    pub rect: Rect,
    pub kind: LayoutNodeKind,
}

/// The frame around the plates of one file in one column.
#[derive(Clone, Debug, PartialEq)]
pub struct FileBracket {
    pub column: Column,
    pub path: String,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutEdge {
    pub from: LayoutKey,
    pub to: LayoutKey,
    pub confidence: RefConfidence,
    pub call_line: Option<usize>,
    pub call_snippet: Option<String>,
    /// Four points, or six when the edge skips a column and runs along a rail above the plates;
    /// every segment is horizontal or vertical.
    pub points: Vec<Pos2>,
    /// Unit vector of the last segment: which way the arrowhead points.
    pub arrow_dir: Vec2,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SchematicLayout {
    pub nodes: Vec<LayoutNode>,
    pub brackets: Vec<FileBracket>,
    pub edges: Vec<LayoutEdge>,
    /// The whole schematic with its margin, from the origin.
    pub bounds: Rect,
}

// ---- Filtering ----------------------------------------------------------------------------------

/// The seeds with their neighbors whose role `only` accepts.
fn with_context<'a>(
    graph: &'a BlastGraph,
    near: &BTreeMap<&'a NodeId, BTreeSet<&'a NodeId>>,
    seeds: Vec<&'a NodeId>,
    only: impl Fn(NodeRole) -> bool,
) -> BTreeSet<&'a NodeId> {
    let mut keep: BTreeSet<&NodeId> = seeds.iter().copied().collect();
    for s in seeds {
        for n in near.get(s).into_iter().flatten() {
            if graph.nodes.get(*n).is_some_and(|n| only(n.role)) {
                keep.insert(n);
            }
        }
    }
    keep
}

/// The nodes that stay after the verdict filter, the query, `hide_tests` and `hide_noise`.
fn visible_nodes(graph: &BlastGraph, filter: &FilterState) -> BTreeSet<NodeId> {
    let mut near: BTreeMap<&NodeId, BTreeSet<&NodeId>> = BTreeMap::new();
    let mut incoming: BTreeMap<&NodeId, Vec<&NodeId>> = BTreeMap::new();
    for e in &graph.edges {
        near.entry(&e.from).or_default().insert(&e.to);
        near.entry(&e.to).or_default().insert(&e.from);
        incoming.entry(&e.to).or_default().push(&e.from);
    }
    let role = |id: &NodeId| graph.nodes.get(id).map(|n| n.role);
    let modified = || {
        graph
            .nodes
            .values()
            .filter(|n| n.role == NodeRole::Modified)
    };
    let mut keep: BTreeSet<&NodeId> = match filter.verdict {
        VerdictFilter::All => graph.nodes.keys().collect(),
        VerdictFilter::SignatureBreaks => with_context(
            graph,
            &near,
            modified()
                .filter(|n| n.change == Some(ChangeKind::Signature))
                .map(|n| &n.id)
                .collect(),
            |r| r != NodeRole::Modified,
        ),
        VerdictFilter::DeletedWithRefs => with_context(
            graph,
            &near,
            modified()
                .filter(|n| n.change == Some(ChangeKind::Deleted) && incoming.contains_key(&n.id))
                .map(|n| &n.id)
                .collect(),
            |r| r != NodeRole::Modified,
        ),
        VerdictFilter::Untested => with_context(
            graph,
            &near,
            modified()
                .filter(|n| {
                    n.change != Some(ChangeKind::Deleted)
                        && !n.is_test
                        && !incoming
                            .get(&n.id)
                            .into_iter()
                            .flatten()
                            .any(|f| role(f) == Some(NodeRole::Test))
                })
                .map(|n| &n.id)
                .collect(),
            |r| r == NodeRole::Reference,
        ),
        VerdictFilter::References => {
            let refs: BTreeSet<&NodeId> = graph
                .nodes
                .values()
                .filter(|n| n.role == NodeRole::Reference)
                .map(|n| &n.id)
                .collect();
            let mut keep = refs.clone();
            keep.extend(
                graph
                    .edges
                    .iter()
                    .filter(|e| refs.contains(&e.from) && role(&e.to) == Some(NodeRole::Modified))
                    .map(|e| &e.to),
            );
            keep
        }
    };
    let query = filter.query.trim().to_lowercase();
    if !query.is_empty() {
        let mut hits: BTreeSet<&NodeId> = BTreeSet::new();
        for id in graph.nodes.keys() {
            if id.symbol.to_lowercase().contains(&query) || id.path.to_lowercase().contains(&query)
            {
                hits.insert(id);
                hits.extend(near.get(id).into_iter().flatten());
            }
        }
        keep.retain(|id| hits.contains(id));
    }
    if filter.hide_tests {
        keep.retain(|id| {
            !graph
                .nodes
                .get(id)
                .is_some_and(|n| n.role == NodeRole::Test || n.is_test)
        });
    }
    if filter.hide_noise {
        keep.retain(|id| !filter.noise.contains(id));
    }
    keep.into_iter().cloned().collect()
}

/// Whether a changed file is folded into one plate.
fn is_collapsed(graph: &BlastGraph, filter: &FilterState, path: &str) -> bool {
    if filter.collapsed_files.contains(path) {
        return true;
    }
    if !graph.auto_collapsed || filter.expanded_files.contains(path) {
        return false;
    }
    !graph.nodes.values().any(|n| {
        n.role == NodeRole::Modified
            && n.id.path == path
            && matches!(n.change, Some(ChangeKind::Signature | ChangeKind::Deleted))
    })
}

// ---- Layout -------------------------------------------------------------------------------------

/// What an edge looks like before it has a route.
struct RawEdge {
    from: LayoutKey,
    to: LayoutKey,
    kind: Column,
    confidence: RefConfidence,
    call_line: Option<usize>,
    call_snippet: Option<String>,
}

#[derive(Clone)]
struct Item {
    key: LayoutKey,
    kind: LayoutNodeKind,
    height: f32,
}

#[derive(Clone)]
struct Group {
    path: String,
    items: Vec<Item>,
}

impl Group {
    fn height(&self) -> f32 {
        let plates: f32 = self.items.iter().map(|i| i.height).sum();
        BRACKET_HEADER
            + plates
            + PLATE_GAP * self.items.len().saturating_sub(1) as f32
            + BRACKET_PAD
    }
}

/// Puts a group's plates under `top` and returns the y under its bracket.
fn place_group(
    column: Column,
    x: f32,
    top: f32,
    group: Group,
    nodes: &mut Vec<LayoutNode>,
    brackets: &mut Vec<FileBracket>,
) -> f32 {
    let bottom = top + group.height();
    brackets.push(FileBracket {
        column,
        path: group.path.clone(),
        rect: Rect::from_min_max(
            pos2(x - BRACKET_PAD, top),
            pos2(x + PLATE_W + BRACKET_PAD, bottom),
        ),
    });
    let mut y = top + BRACKET_HEADER;
    for item in group.items {
        nodes.push(LayoutNode {
            key: item.key,
            column,
            rect: Rect::from_min_size(pos2(x, y), vec2(PLATE_W, item.height)),
            kind: item.kind,
        });
        y += item.height + PLATE_GAP;
    }
    bottom
}

fn symbol_height(n: &SymbolNode) -> f32 {
    match n.role {
        NodeRole::Modified => MODIFIED_H,
        _ if n.snippet.is_some() => SNIPPET_H,
        _ => COMPACT_H,
    }
}

fn better(new: &RawEdge, old: &RawEdge) -> bool {
    (
        new.confidence,
        std::cmp::Reverse(new.call_line.unwrap_or(usize::MAX)),
    ) > (
        old.confidence,
        std::cmp::Reverse(old.call_line.unwrap_or(usize::MAX)),
    )
}

fn mean(ys: impl Iterator<Item = f32>) -> Option<f32> {
    let (sum, n) = ys.fold((0.0, 0), |(s, n), y| (s + y, n + 1));
    (n > 0).then(|| sum / n as f32)
}

/// A channel's lane positions: evenly spaced between `lo` and `hi`, snapped to pixels.
fn lane_x(lo: f32, hi: f32, i: usize, n: usize) -> f32 {
    (lo + (i + 1) as f32 * (hi - lo) / (n + 1) as f32).round()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Left,
    Right,
}

pub fn compute_layout(graph: &BlastGraph, filter: &FilterState) -> SchematicLayout {
    let keep = visible_nodes(graph, filter);
    let kept = |id: &NodeId| keep.contains(id);

    // ---- The Modified column's plates: symbols, or one plate per folded file.
    let mut files: BTreeMap<&str, Vec<&SymbolNode>> = BTreeMap::new();
    for n in graph.nodes.values() {
        if n.role == NodeRole::Modified && kept(&n.id) {
            files.entry(n.id.path.as_str()).or_default().push(n);
        }
    }
    let mut key_of: BTreeMap<&NodeId, LayoutKey> = BTreeMap::new();
    let mut mod_groups: Vec<(u8, Group)> = Vec::new();
    for (path, mut syms) in files {
        syms.sort_by(|a, b| (a.id.start_line, &a.id.symbol).cmp(&(b.id.start_line, &b.id.symbol)));
        let has_refs = |n: &SymbolNode| graph.edges.iter().any(|e| e.to == n.id && kept(&e.from));
        let rank = if syms
            .iter()
            .any(|n| n.change == Some(ChangeKind::Deleted) && has_refs(n))
        {
            0
        } else if syms.iter().any(|n| n.change == Some(ChangeKind::Signature)) {
            1
        } else {
            2
        };
        let items = if is_collapsed(graph, filter, path) {
            let key = LayoutKey::FileGroup(path.to_string());
            for n in &syms {
                key_of.insert(&n.id, key.clone());
            }
            vec![Item {
                kind: LayoutNodeKind::FileGroup {
                    path: path.to_string(),
                    symbol_count: syms.len(),
                    members: syms.iter().map(|n| n.id.clone()).collect(),
                    added: syms.iter().map(|n| n.added).sum(),
                    removed: syms.iter().map(|n| n.removed).sum(),
                },
                key,
                height: COMPACT_H,
            }]
        } else {
            syms.iter()
                .map(|n| {
                    key_of.insert(&n.id, LayoutKey::Symbol(n.id.clone()));
                    Item {
                        key: LayoutKey::Symbol(n.id.clone()),
                        kind: LayoutNodeKind::Symbol((*n).clone()),
                        height: MODIFIED_H,
                    }
                })
                .collect()
        };
        mod_groups.push((
            rank,
            Group {
                path: path.to_string(),
                items,
            },
        ));
    }
    mod_groups.sort_by(|a, b| (a.0, &a.1.path).cmp(&(b.0, &b.1.path)));

    // ---- Edges between plates, folded files merged.
    let mut raw: BTreeMap<(LayoutKey, LayoutKey), RawEdge> = BTreeMap::new();
    for e in &graph.edges {
        if !kept(&e.from) || !kept(&e.to) {
            continue;
        }
        let (Some(from_node), Some(to)) = (graph.nodes.get(&e.from), key_of.get(&e.to)) else {
            continue;
        };
        let from = match from_node.role {
            NodeRole::Modified => match key_of.get(&e.from) {
                Some(k) => k.clone(),
                None => continue,
            },
            _ => LayoutKey::Symbol(e.from.clone()),
        };
        if from == *to {
            continue;
        }
        let kind = match from_node.role {
            NodeRole::Reference => Column::Reference,
            NodeRole::Modified => Column::Modified,
            NodeRole::Test => Column::Test,
        };
        let edge = RawEdge {
            from: from.clone(),
            to: to.clone(),
            kind,
            confidence: e.confidence,
            call_line: e.call_line,
            call_snippet: e.call_snippet.clone(),
        };
        match raw.get(&(from.clone(), to.clone())) {
            Some(old) if !better(&edge, old) => {}
            _ => {
                raw.insert((from, to.clone()), edge);
            }
        }
    }
    // ---- Modified sub-columns: a changed symbol sits right of the changed symbols calling it.
    let mod_keys: BTreeSet<LayoutKey> = mod_groups
        .iter()
        .flat_map(|(_, g)| g.items.iter().map(|i| i.key.clone()))
        .collect();
    let layer_of = mod_layers(&mod_keys, &raw);
    let k = layer_of.values().max().map_or(1, |m| m + 1);
    let top0 = MARGIN;

    // ---- Plates go down the page first, at provisional column x positions (heights never
    // depend on x); once the trunks are packed, each column moves right by what its channels need.
    let col_left = column_lefts(&vec![0; k + 1]);
    let (ref_x, test_x) = (col_left[0], col_left[k + 1]);

    let mut by_layer: Vec<Vec<(u8, Group)>> = (0..k).map(|_| Vec::new()).collect();
    for (rank, group) in mod_groups {
        // A file whose symbols sit in several sub-columns gets a bracket in each.
        let mut split: BTreeMap<usize, Vec<Item>> = BTreeMap::new();
        for item in group.items {
            let layer = layer_of.get(&item.key).copied().unwrap_or(0);
            split.entry(layer).or_default().push(item);
        }
        for (layer, items) in split {
            by_layer[layer].push((
                rank,
                Group {
                    path: group.path.clone(),
                    items,
                },
            ));
        }
    }
    let mut callers: BTreeMap<&LayoutKey, Vec<&LayoutKey>> = BTreeMap::new();
    for e in raw.values().filter(|e| e.kind == Column::Modified) {
        let (lf, lt) = (layer_of.get(&e.from), layer_of.get(&e.to));
        if lf < lt {
            callers.entry(&e.to).or_default().push(&e.from);
        }
    }
    // The Modified sub-columns, top to bottom in risk order. `hint` pulls a first-sub-column file
    // down level with the side plates calling into it; later sub-columns follow their callers.
    let place_mods = |hint: &BTreeMap<LayoutKey, f32>| {
        let mut mod_nodes = Vec::new();
        let mut mod_brackets = Vec::new();
        let mut center_y: BTreeMap<LayoutKey, f32> = BTreeMap::new();
        for (layer, groups) in by_layer.iter().enumerate() {
            let x = col_left[layer + 1];
            let mut level: Vec<(Option<f32>, u8, Group)> = groups
                .iter()
                .map(|(rank, group)| {
                    let y = if layer == 0 {
                        mean(group.items.iter().filter_map(|i| hint.get(&i.key).copied()))
                    } else {
                        mean(
                            group
                                .items
                                .iter()
                                .flat_map(|i| callers.get(&i.key).into_iter().flatten())
                                .collect::<BTreeSet<_>>()
                                .into_iter()
                                .filter_map(|c| center_y.get(*c).copied()),
                        )
                    };
                    (y, *rank, group.clone())
                })
                .collect();
            if layer > 0 {
                level.sort_by(|a, b| {
                    a.0.unwrap_or(f32::MAX)
                        .total_cmp(&b.0.unwrap_or(f32::MAX))
                        .then_with(|| (a.1, &a.2.path).cmp(&(b.1, &b.2.path)))
                });
            }
            let mut cursor = top0;
            for (y, _, group) in level {
                let plates = group.height() - BRACKET_HEADER - BRACKET_PAD;
                let desired = y.map_or(0.0, |y| (y - BRACKET_HEADER - plates / 2.0).round());
                let before = mod_nodes.len();
                cursor = place_group(
                    Column::Modified,
                    x,
                    cursor.max(desired),
                    group,
                    &mut mod_nodes,
                    &mut mod_brackets,
                ) + BRACKET_GAP;
                for n in &mod_nodes[before..] {
                    center_y.insert(n.key.clone(), n.rect.center().y);
                }
            }
        }
        (mod_nodes, mod_brackets, center_y)
    };

    // ---- The side columns, each group near the plates it points at.
    let place_sides = |center_y: &BTreeMap<LayoutKey, f32>| {
        let mut side_nodes: BTreeMap<Column, Vec<LayoutNode>> = BTreeMap::new();
        let mut side_brackets: BTreeMap<Column, Vec<FileBracket>> = BTreeMap::new();
        for (column, role, x) in [
            (Column::Reference, NodeRole::Reference, ref_x),
            (Column::Test, NodeRole::Test, test_x),
        ] {
            let mut targets: BTreeMap<&NodeId, BTreeSet<&LayoutKey>> = BTreeMap::new();
            for e in raw.values().filter(|e| e.kind == column) {
                if let LayoutKey::Symbol(id) = &e.from {
                    targets.entry(id).or_default().insert(&e.to);
                }
            }
            let node_y = |id: &NodeId| {
                mean(
                    targets
                        .get(id)
                        .into_iter()
                        .flatten()
                        .filter_map(|k| center_y.get(*k).copied()),
                )
            };
            let mut by_path: BTreeMap<&str, Vec<&SymbolNode>> = BTreeMap::new();
            for n in graph.nodes.values() {
                if n.role == role && kept(&n.id) {
                    by_path.entry(n.id.path.as_str()).or_default().push(n);
                }
            }
            let mut groups: Vec<(Option<f32>, Group)> = Vec::new();
            for (path, mut syms) in by_path {
                let group_y = mean(
                    syms.iter()
                        .flat_map(|n| targets.get(&n.id).into_iter().flatten())
                        .copied()
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .filter_map(|k| center_y.get(k).copied()),
                );
                syms.sort_by(|a, b| {
                    let (ya, yb) = (node_y(&a.id), node_y(&b.id));
                    ya.unwrap_or(f32::MAX)
                        .total_cmp(&yb.unwrap_or(f32::MAX))
                        .then_with(|| a.id.start_line.cmp(&b.id.start_line))
                        .then_with(|| a.id.symbol.cmp(&b.id.symbol))
                });
                let items = syms
                    .iter()
                    .map(|n| Item {
                        key: LayoutKey::Symbol(n.id.clone()),
                        kind: LayoutNodeKind::Symbol((*n).clone()),
                        height: symbol_height(n),
                    })
                    .collect();
                groups.push((
                    group_y,
                    Group {
                        path: path.to_string(),
                        items,
                    },
                ));
            }
            groups.sort_by(|a, b| {
                a.0.unwrap_or(f32::MAX)
                    .total_cmp(&b.0.unwrap_or(f32::MAX))
                    .then_with(|| a.1.path.cmp(&b.1.path))
            });
            let (mut col_nodes, mut col_brackets) = (Vec::new(), Vec::new());
            let mut cursor = top0;
            for (bary, group) in groups {
                let desired = bary.map_or(0.0, |y| (y - group.height() / 2.0).round());
                cursor = place_group(
                    column,
                    x,
                    cursor.max(desired),
                    group,
                    &mut col_nodes,
                    &mut col_brackets,
                ) + BRACKET_GAP;
            }
            side_nodes.insert(column, col_nodes);
            side_brackets.insert(column, col_brackets);
        }
        (side_nodes, side_brackets)
    };

    // Changed plates first, the side columns level with them; then each changed file moves down
    // (never up, never out of risk order) to the middle of its callers and the side columns
    // follow. Without that second sweep a column of 400 references stretches far below the
    // changed plates it calls and every trunk runs the length of the page.
    let (mut mod_nodes, mut mod_brackets, mut center_y) = place_mods(&BTreeMap::new());
    let (mut side_nodes, mut side_brackets) = place_sides(&center_y);
    for _ in 0..SWEEPS {
        let side_y: BTreeMap<&LayoutKey, f32> = side_nodes
            .values()
            .flatten()
            .map(|n| (&n.key, n.rect.center().y))
            .collect();
        let mut pull: BTreeMap<LayoutKey, Vec<f32>> = BTreeMap::new();
        for e in raw.values().filter(|e| e.kind != Column::Modified) {
            if let Some(y) = side_y.get(&e.from) {
                pull.entry(e.to.clone()).or_default().push(*y);
            }
        }
        let hint: BTreeMap<LayoutKey, f32> = pull
            .into_iter()
            .filter_map(|(key, ys)| Some((key, mean(ys.into_iter())?)))
            .collect();
        (mod_nodes, mod_brackets, center_y) = place_mods(&hint);
        (side_nodes, side_brackets) = place_sides(&center_y);
    }
    let mut nodes: Vec<LayoutNode> = Vec::new();
    let mut brackets: Vec<FileBracket> = Vec::new();
    nodes.extend(side_nodes.remove(&Column::Reference).unwrap_or_default());
    nodes.extend(mod_nodes);
    nodes.extend(side_nodes.remove(&Column::Test).unwrap_or_default());
    brackets.extend(side_brackets.remove(&Column::Reference).unwrap_or_default());
    brackets.extend(mod_brackets);
    brackets.extend(side_brackets.remove(&Column::Test).unwrap_or_default());

    // An edge that skips columns crosses the columns between at the free height nearest its
    // target: straight in when that height is clear, else through the nearest gap, never up to a
    // band above the whole page.
    let crossing = crossings(&nodes, &brackets, &raw, &layer_of, k, &col_left);
    let (lane, lanes) = pack_trunks(&nodes, &raw, &layer_of, k, &crossing);
    let final_left = column_lefts(&lanes);
    // Every plate and bracket sits at one provisional column x; move it to its column's final x.
    let dx = |x: f32| {
        col_left
            .iter()
            .zip(&final_left)
            .find(|(old, _)| (**old - x).abs() < 0.5)
            .map_or(0.0, |(old, new)| new - old)
    };
    for n in &mut nodes {
        n.rect = n.rect.translate(vec2(dx(n.rect.min.x), 0.0));
    }
    for b in &mut brackets {
        b.rect = b.rect.translate(vec2(dx(b.rect.min.x + BRACKET_PAD), 0.0));
    }
    let edges = route(
        &nodes,
        &raw,
        &layer_of,
        &final_left,
        &crossing,
        (&lane, &lanes),
    );

    let (mut max_x, mut max_y) = (final_left[k] + PLATE_W + BRACKET_PAD, top0);
    for r in nodes
        .iter()
        .map(|n| n.rect)
        .chain(brackets.iter().map(|b| b.rect))
    {
        max_x = max_x.max(r.max.x);
        max_y = max_y.max(r.max.y);
    }
    SchematicLayout {
        nodes,
        brackets,
        edges,
        bounds: Rect::from_min_max(Pos2::ZERO, pos2(max_x + MARGIN, max_y + MARGIN)),
    }
}

// ---- Sub-columns and routing --------------------------------------------------------------------

/// The sub-column of each changed plate: the longest chain of changed callers above it. A cycle is
/// broken at the edge that closes it (the first in key order), and depth stops at
/// [`MAX_MOD_LAYERS`], so a pathological graph never runs away sideways.
fn mod_layers(
    keys: &BTreeSet<LayoutKey>,
    raw: &BTreeMap<(LayoutKey, LayoutKey), RawEdge>,
) -> BTreeMap<LayoutKey, usize> {
    // `raw` is ordered by (from, to), so each list is already in key order.
    let mut adj: BTreeMap<&LayoutKey, Vec<&LayoutKey>> = BTreeMap::new();
    for e in raw.values().filter(|e| e.kind == Column::Modified) {
        if keys.contains(&e.from) && keys.contains(&e.to) {
            adj.entry(&e.from).or_default().push(&e.to);
        }
    }
    // Depth-first from every plate in key order; an edge into a plate still being visited closes
    // a cycle.
    let mut state: BTreeMap<&LayoutKey, u8> = BTreeMap::new();
    let mut closing: BTreeSet<(&LayoutKey, &LayoutKey)> = BTreeSet::new();
    for root in keys {
        if state.contains_key(root) {
            continue;
        }
        state.insert(root, 1);
        let mut stack: Vec<(&LayoutKey, usize)> = vec![(root, 0)];
        while let Some(top) = stack.last_mut() {
            let (u, i) = (top.0, top.1);
            top.1 += 1;
            match adj.get(u).and_then(|v| v.get(i)).copied() {
                None => {
                    state.insert(u, 2);
                    stack.pop();
                }
                Some(w) => match state.get(w) {
                    Some(1) => {
                        closing.insert((u, w));
                    }
                    Some(_) => {}
                    None => {
                        state.insert(w, 1);
                        stack.push((w, 0));
                    }
                },
            }
        }
    }
    // Longest path over what is left, which is acyclic.
    let mut indegree: BTreeMap<&LayoutKey, usize> = keys.iter().map(|k| (k, 0)).collect();
    for (u, vs) in &adj {
        for v in vs.iter().filter(|v| !closing.contains(&(*u, **v))) {
            if let Some(d) = indegree.get_mut(*v) {
                *d += 1;
            }
        }
    }
    let mut layer: BTreeMap<&LayoutKey, usize> = keys.iter().map(|k| (k, 0)).collect();
    let mut ready: std::collections::VecDeque<&LayoutKey> = indegree
        .iter()
        .filter(|(_, d)| **d == 0)
        .map(|(k, _)| *k)
        .collect();
    while let Some(u) = ready.pop_front() {
        let lu = layer.get(u).copied().unwrap_or(0);
        for v in adj.get(u).into_iter().flatten() {
            if closing.contains(&(u, *v)) {
                continue;
            }
            if let Some(l) = layer.get_mut(*v) {
                *l = (*l).max(lu + 1).min(MAX_MOD_LAYERS - 1);
            }
            if let Some(d) = indegree.get_mut(*v) {
                *d -= 1;
                if *d == 0 {
                    ready.push_back(v);
                }
            }
        }
    }
    layer.into_iter().map(|(k, l)| (k.clone(), l)).collect()
}

/// Where an edge leaves and enters, in channels: channel `c` lies between column `c` and column
/// `c + 1`, the columns being the Reference one, each Modified sub-column, then the Test one.
#[derive(Clone, Copy)]
struct Ports {
    src_ch: usize,
    dst_ch: usize,
    src_side: Side,
    dst_side: Side,
}

fn edge_ports(e: &RawEdge, layer_of: &BTreeMap<LayoutKey, usize>, k: usize) -> Ports {
    let to_col = layer_of.get(&e.to).copied().unwrap_or(0) + 1;
    match e.kind {
        // A test calls leftwards: out of its left side, into the right side of the plate.
        Column::Test => Ports {
            src_ch: k,
            dst_ch: to_col,
            src_side: Side::Left,
            dst_side: Side::Right,
        },
        kind => {
            let from_col = match kind {
                Column::Reference => 0,
                _ => layer_of.get(&e.from).copied().unwrap_or(0) + 1,
            };
            Ports {
                src_ch: from_col,
                dst_ch: to_col - 1,
                src_side: Side::Right,
                dst_side: Side::Left,
            }
        }
    }
}

/// An edge whose ends open on the same channel is a plain four-point route; any other (it skips a
/// column, or runs back) needs a corridor or a rail.
fn is_rail(p: &Ports) -> bool {
    p.src_ch != p.dst_ch
}

/// How an edge runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// Along the target's trunk in the channel beside it.
    Plain,
    /// Along the target's trunk in the source's channel, then straight across the columns
    /// between, at the target's height.
    Corridor,
    /// Up or down the target's trunk in the source's channel to its crossing, across the columns
    /// between there, and along the target's trunk beside it.
    Crossing,
}

/// Where a skipping edge crosses the columns between its ends, by source channel, source side
/// and target. The side tells a test leaving leftwards from a changed caller running back into the
/// same target through the same channel.
type Crossings = BTreeMap<(usize, Side, LayoutKey), f32>;

fn shape(p: &Ports, to: &LayoutKey, yt: f32, crossing: &Crossings) -> Shape {
    if !is_rail(p) {
        Shape::Plain
    } else if crossing.get(&(p.src_ch, p.src_side, to.clone())) == Some(&yt) {
        Shape::Corridor
    } else {
        Shape::Crossing
    }
}

/// Picks every skipping edge's crossing: the free height nearest its target, so its climb stays
/// short. Free means clear of the brackets of every column it crosses by `CROSSING_CLEAR`, and of
/// the crossings already taken over a touching span by `RAIL_STEP`. The target's own height
/// comes first (a straight corridor); then the middle of the gaps around the brackets it would
/// cross; then a row under everything, which is always free.
fn crossings(
    nodes: &[LayoutNode],
    brackets: &[FileBracket],
    raw: &BTreeMap<(LayoutKey, LayoutKey), RawEdge>,
    layer_of: &BTreeMap<LayoutKey, usize>,
    k: usize,
    col_left: &[f32],
) -> Crossings {
    let mut busy: Vec<Vec<(f32, f32)>> = vec![Vec::new(); col_left.len()];
    for b in brackets {
        let x = b.rect.min.x + BRACKET_PAD;
        if let Some(c) = col_left.iter().position(|l| (*l - x).abs() < 0.5) {
            busy[c].push((b.rect.min.y, b.rect.max.y));
        }
    }
    let floor =
        busy.iter().flatten().map(|s| s.1).fold(MARGIN, f32::max) + (BRACKET_GAP / 2.0).round();
    let y_of: BTreeMap<&LayoutKey, f32> = nodes
        .iter()
        .map(|n| (&n.key, n.rect.center().y.round()))
        .collect();
    let half_gap = (BRACKET_GAP / 2.0).round();
    let mut taken: Vec<(f32, usize, usize)> = Vec::new();
    let mut out = Crossings::new();
    for e in raw.values() {
        let p = edge_ports(e, layer_of, k);
        let key = (p.src_ch, p.src_side, e.to.clone());
        if !is_rail(&p) || out.contains_key(&key) {
            continue;
        }
        let Some(&yt) = y_of.get(&e.to) else {
            continue;
        };
        let (lo, hi) = (p.src_ch.min(p.dst_ch), p.src_ch.max(p.dst_ch));
        let cols = lo + 1..=hi;
        let clear_of_brackets = |y: f32| {
            cols.clone().all(|c| {
                busy.get(c).is_none_or(|spans| {
                    spans.iter().all(|(top, bottom)| {
                        y + CROSSING_CLEAR < *top || y - CROSSING_CLEAR > *bottom
                    })
                })
            })
        };
        let clear_of_crossings = |y: f32| {
            taken
                .iter()
                .all(|(ty, tlo, thi)| (ty - y).abs() >= RAIL_STEP || *thi < lo || hi < *tlo)
        };
        let mut candidates = vec![yt];
        for c in cols.clone() {
            for (top, bottom) in busy.get(c).into_iter().flatten() {
                candidates.push((top - half_gap).max(MARGIN / 2.0));
                candidates.push(bottom + half_gap);
            }
        }
        candidates.sort_by(|a, b| {
            (a - yt)
                .abs()
                .total_cmp(&(b - yt).abs())
                .then(a.total_cmp(b))
        });
        let y = candidates
            .into_iter()
            .find(|y| clear_of_brackets(*y) && clear_of_crossings(*y))
            .unwrap_or_else(|| {
                // Under everything: only other crossings can be in the way.
                (0..)
                    .map(|i| floor + i as f32 * RAIL_STEP)
                    .find(|y| clear_of_crossings(*y))
                    .unwrap_or(floor)
            })
            .round();
        taken.push((y, lo, hi));
        out.insert(key, y);
    }
    out
}

/// A vertical trunk in channel `.0`, shared by every edge entering `.2` through it (`.1` false),
/// or by every edge leaving through it towards `.2`'s crossing (`.1` true): however many plates
/// call a target, they reach it along one line.
type Trunk = (usize, bool, LayoutKey);

/// Each trunk's lane, and each channel's lane count.
type Lanes<'a> = (&'a BTreeMap<Trunk, usize>, &'a [usize]);

/// Packs each channel's trunks into lanes. Trunks whose spans down the page stay `TRUNK_GAP`
/// apart share a lane, so a channel is only as wide as its busiest stretch, never one lane per
/// target. Returns each trunk's lane and each channel's lane count.
fn pack_trunks(
    nodes: &[LayoutNode],
    raw: &BTreeMap<(LayoutKey, LayoutKey), RawEdge>,
    layer_of: &BTreeMap<LayoutKey, usize>,
    k: usize,
    crossing: &Crossings,
) -> (BTreeMap<Trunk, usize>, Vec<usize>) {
    let y_of: BTreeMap<&LayoutKey, f32> = nodes
        .iter()
        .map(|n| (&n.key, n.rect.center().y.round()))
        .collect();
    let mut span: BTreeMap<Trunk, (f32, f32)> = BTreeMap::new();
    let mut grow = |t: Trunk, a: f32, b: f32| {
        let s = span.entry(t).or_insert((a.min(b), a.max(b)));
        *s = (s.0.min(a.min(b)), s.1.max(a.max(b)));
    };
    for e in raw.values() {
        let (Some(&yf), Some(&yt)) = (y_of.get(&e.from), y_of.get(&e.to)) else {
            continue;
        };
        let p = edge_ports(e, layer_of, k);
        match shape(&p, &e.to, yt, crossing) {
            Shape::Plain => grow((p.dst_ch, false, e.to.clone()), yf, yt),
            Shape::Corridor => grow((p.src_ch, false, e.to.clone()), yf, yt),
            Shape::Crossing => {
                let Some(&cy) = crossing.get(&(p.src_ch, p.src_side, e.to.clone())) else {
                    continue;
                };
                grow((p.src_ch, true, e.to.clone()), yf, cy);
                grow((p.dst_ch, false, e.to.clone()), cy, yt);
            }
        }
    }
    let mut by_channel: Vec<Vec<(f32, f32, Trunk)>> = vec![Vec::new(); k + 1];
    for (t, (lo, hi)) in span {
        if let Some(list) = by_channel.get_mut(t.0) {
            list.push((lo, hi, t));
        }
    }
    let mut lane = BTreeMap::new();
    let mut counts = Vec::with_capacity(k + 1);
    for mut list in by_channel {
        list.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then(a.1.total_cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        let mut end: Vec<f32> = Vec::new();
        for (lo, hi, t) in list {
            let i = match end.iter().position(|e| *e + TRUNK_GAP <= lo) {
                Some(i) => {
                    end[i] = hi;
                    i
                }
                None => {
                    end.push(hi);
                    end.len() - 1
                }
            };
            lane.insert(t, i);
        }
        counts.push(end.len());
    }
    (lane, counts)
}

/// How wide a channel carrying `lanes` lanes is: compact until its lanes need `LANE_GAP` each.
fn channel_width(lanes: usize) -> f32 {
    CHANNEL.max((2.0 * LANE_INSET + LANE_GAP * (lanes + 1) as f32).round())
}

/// The left x of the Reference column, each Modified sub-column, then the Test column, for the
/// lane counts of the channels between them.
fn column_lefts(lanes: &[usize]) -> Vec<f32> {
    let mut left = vec![MARGIN + BRACKET_PAD];
    for n in lanes {
        let prev = left[left.len() - 1];
        left.push(prev + PLATE_W + channel_width(*n));
    }
    left
}

/// Gives every edge its route (see [`Shape`]); all segments are horizontal or vertical, and every
/// edge into a target shares that target's trunk in each channel it uses.
fn route(
    nodes: &[LayoutNode],
    raw: &BTreeMap<(LayoutKey, LayoutKey), RawEdge>,
    layer_of: &BTreeMap<LayoutKey, usize>,
    col_left: &[f32],
    crossing: &Crossings,
    (lane, lanes): Lanes<'_>,
) -> Vec<LayoutEdge> {
    let k = col_left.len().saturating_sub(2);
    let rects: BTreeMap<&LayoutKey, Rect> = nodes.iter().map(|n| (&n.key, n.rect)).collect();
    let trunk_x = |t: Trunk| -> Option<f32> {
        let i = *lane.get(&t)?;
        let c = t.0;
        let lo = col_left.get(c)? + PLATE_W + LANE_INSET;
        let hi = col_left.get(c + 1)? - LANE_INSET;
        Some(lane_x(lo, hi, i, *lanes.get(c)?))
    };
    let mut out = Vec::with_capacity(raw.len());
    for e in raw.values() {
        let (Some(rf), Some(rt)) = (rects.get(&e.from), rects.get(&e.to)) else {
            continue;
        };
        let p = edge_ports(e, layer_of, k);
        let x_of = |r: &Rect, side: Side| match side {
            Side::Left => r.min.x,
            Side::Right => r.max.x,
        };
        let (xf, xt) = (x_of(rf, p.src_side), x_of(rt, p.dst_side));
        let (yf, yt) = (rf.center().y.round(), rt.center().y.round());
        let (points, last_x) = match shape(&p, &e.to, yt, crossing) {
            Shape::Plain | Shape::Corridor => {
                let ch = if is_rail(&p) { p.src_ch } else { p.dst_ch };
                let Some(x) = trunk_x((ch, false, e.to.clone())) else {
                    continue;
                };
                (
                    vec![pos2(xf, yf), pos2(x, yf), pos2(x, yt), pos2(xt, yt)],
                    x,
                )
            }
            Shape::Crossing => {
                let (Some(up), Some(down), Some(&ry)) = (
                    trunk_x((p.src_ch, true, e.to.clone())),
                    trunk_x((p.dst_ch, false, e.to.clone())),
                    crossing.get(&(p.src_ch, p.src_side, e.to.clone())),
                ) else {
                    continue;
                };
                (
                    vec![
                        pos2(xf, yf),
                        pos2(up, yf),
                        pos2(up, ry),
                        pos2(down, ry),
                        pos2(down, yt),
                        pos2(xt, yt),
                    ],
                    down,
                )
            }
        };
        out.push(LayoutEdge {
            arrow_dir: vec2((xt - last_x).signum(), 0.0),
            points,
            from: e.from.clone(),
            to: e.to.clone(),
            confidence: e.confidence,
            call_line: e.call_line,
            call_snippet: e.call_snippet.clone(),
        });
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn id(path: &str, symbol: &str, line: usize) -> NodeId {
        NodeId {
            path: path.into(),
            symbol: symbol.into(),
            start_line: line,
        }
    }

    fn node(
        path: &str,
        symbol: &str,
        line: usize,
        role: NodeRole,
        change: Option<ChangeKind>,
    ) -> SymbolNode {
        SymbolNode {
            id: id(path, symbol, line),
            role,
            change,
            end_line: line + 5,
            added: 2,
            removed: 1,
            is_test: role == NodeRole::Test,
            confidence: None,
            snippet: (role != NodeRole::Modified).then(|| format!("{symbol}()")),
        }
    }

    fn edge(from: &SymbolNode, to: &SymbolNode, conf: RefConfidence, line: usize) -> BlastEdge {
        BlastEdge {
            from: from.id.clone(),
            to: to.id.clone(),
            confidence: conf,
            call_line: Some(line),
            call_snippet: Some(format!("call {line}")),
        }
    }

    fn graph(nodes: Vec<SymbolNode>, edges: Vec<BlastEdge>, auto_collapsed: bool) -> BlastGraph {
        BlastGraph {
            repo_root: PathBuf::from("/r"),
            analyzed_dir: PathBuf::from("/r"),
            source_label: String::new(),
            nodes: nodes.into_iter().map(|n| (n.id.clone(), n)).collect(),
            edges,
            file_diffs: BTreeMap::new(),
            verdict: Verdict::default(),
            auto_collapsed,
        }
    }

    /// Changed `f` (signature) and `g` (body) in a.rs, a deleted `h` and an added `k` in b.rs,
    /// two reference files, a test, and `g` calling `f`.
    fn sample() -> BlastGraph {
        let m = NodeRole::Modified;
        let f = node("a.rs", "f", 1, m, Some(ChangeKind::Signature));
        let g = node("a.rs", "g", 10, m, Some(ChangeKind::Body));
        let h = node("b.rs", "h", 3, m, Some(ChangeKind::Deleted));
        let k = node("b.rs", "k", 20, m, Some(ChangeKind::Added));
        let caller = node("r1.rs", "caller", 4, NodeRole::Reference, None);
        let other = node("r1.rs", "other", 30, NodeRole::Reference, None);
        let user = node("r2.rs", "user", 7, NodeRole::Reference, None);
        let test_f = node("t.rs", "test_f", 2, NodeRole::Test, None);
        let edges = vec![
            edge(&caller, &f, RefConfidence::Qualified, 5),
            edge(&other, &g, RefConfidence::NameOnly, 31),
            edge(&user, &h, RefConfidence::NameOnly, 8),
            edge(&user, &f, RefConfidence::Low, 9),
            edge(&test_f, &f, RefConfidence::Qualified, 3),
            edge(&g, &f, RefConfidence::NameOnly, 12),
        ];
        graph(vec![f, g, h, k, caller, other, user, test_f], edges, false)
    }

    fn symbols(l: &SchematicLayout) -> BTreeSet<String> {
        l.nodes
            .iter()
            .filter_map(|n| match &n.key {
                LayoutKey::Symbol(id) => Some(id.symbol.clone()),
                LayoutKey::FileGroup(_) => None,
            })
            .collect()
    }

    fn names(l: &SchematicLayout) -> Vec<&str> {
        let mut v: Vec<&str> = symbols_ref(l);
        v.sort();
        v
    }

    fn symbols_ref(l: &SchematicLayout) -> Vec<&str> {
        l.nodes
            .iter()
            .filter_map(|n| match &n.key {
                LayoutKey::Symbol(id) => Some(id.symbol.as_str()),
                LayoutKey::FileGroup(_) => None,
            })
            .collect()
    }

    fn filtered(g: &BlastGraph, f: FilterState) -> Vec<String> {
        symbols(&compute_layout(g, &f)).into_iter().collect()
    }

    fn assert_clean(l: &SchematicLayout) {
        for (i, a) in l.nodes.iter().enumerate() {
            for b in &l.nodes[i + 1..] {
                assert!(
                    !a.rect.intersects(b.rect),
                    "{:?} overlaps {:?}",
                    a.key,
                    b.key
                );
            }
        }
        for (i, a) in l.brackets.iter().enumerate() {
            for b in &l.brackets[i + 1..] {
                assert!(
                    !(a.column == b.column && a.rect.intersects(b.rect)),
                    "brackets {} and {}",
                    a.path,
                    b.path
                );
            }
        }
        for n in &l.nodes {
            assert!(l.bounds.contains_rect(n.rect));
            // Pixel snapped.
            for v in [n.rect.min.x, n.rect.min.y, n.rect.width(), n.rect.height()] {
                assert_eq!(v, v.round());
            }
        }
        for e in &l.edges {
            assert!(matches!(e.points.len(), 4 | 6), "{} points", e.points.len());
            for w in e.points.windows(2) {
                assert!(
                    w[0].x == w[1].x || w[0].y == w[1].y,
                    "{:?} -> {:?} is not orthogonal",
                    e.from,
                    e.to
                );
            }
            // No segment runs through a plate (touching the port on its side is fine).
            assert_trunks_apart(l);
            for w in e.points.windows(2) {
                let seg = Rect::from_two_pos(w[0], w[1]);
                for n in &l.nodes {
                    assert!(
                        !n.rect.shrink(1.0).intersects(seg),
                        "{:?} -> {:?} crosses {:?}",
                        e.from,
                        e.to,
                        n.key
                    );
                }
            }
        }
    }

    #[test]
    fn the_same_graph_always_lays_out_the_same() {
        let g = sample();
        let f = FilterState::default();
        let (a, b) = (compute_layout(&g, &f), compute_layout(&g, &f));
        assert_eq!(a.nodes, b.nodes);
        assert_eq!(a.brackets, b.brackets);
        assert_eq!(a.edges, b.edges);
        assert_eq!(a, b);
    }

    #[test]
    fn plates_do_not_overlap_and_edges_are_orthogonal() {
        let l = compute_layout(&sample(), &FilterState::default());
        assert_eq!(l.nodes.len(), 8);
        assert_clean(&l);
        let col = |c: Column| l.nodes.iter().filter(|n| n.column == c).count();
        assert_eq!(
            (
                col(Column::Reference),
                col(Column::Modified),
                col(Column::Test)
            ),
            (3, 4, 1)
        );
        // Plates sit on the fixed grid: 240 wide, columns a channel apart.
        let x = |c: Column| l.nodes.iter().find(|n| n.column == c).unwrap().rect.min.x;
        assert_eq!(x(Column::Reference), MARGIN + BRACKET_PAD);
        assert!(l.nodes.iter().all(|n| n.rect.width() == PLATE_W));
        assert_eq!(
            x(Column::Modified) - x(Column::Reference) - PLATE_W,
            CHANNEL
        );
        // Each file's plates share one bracket, but a.rs has `g` and `f`, which sit in two
        // sub-columns (g calls f): 5 files' worth plus that second bracket.
        assert_eq!(l.brackets.len(), 6);
    }

    #[test]
    fn modified_files_are_ordered_by_risk_then_lines() {
        let l = compute_layout(&sample(), &FilterState::default());
        let modified: Vec<(&str, f32)> = l
            .nodes
            .iter()
            .filter(|n| n.column == Column::Modified)
            .filter_map(|n| match &n.key {
                LayoutKey::Symbol(id) => Some((id.symbol.as_str(), n.rect.min.y)),
                _ => None,
            })
            .collect();
        // b.rs has a deleted symbol that is still referenced, then a.rs. `g` calls `f`, so `f`
        // moves to the next sub-column, level with `g`.
        let order: Vec<&str> = modified.iter().map(|m| m.0).collect();
        assert_eq!(order, ["h", "k", "g", "f"]);
        assert!(modified[..3].windows(2).all(|w| w[0].1 < w[1].1));
        assert_eq!(modified[3].1, modified[2].1);
        // The brackets keep at least the spacing of the spec; a file moves further down only to
        // sit level with its callers.
        let b: Vec<&FileBracket> = l
            .brackets
            .iter()
            .filter(|b| b.column == Column::Modified)
            .collect();
        assert!(b[1].rect.min.y - b[0].rect.max.y >= BRACKET_GAP);
        let first = l
            .nodes
            .iter()
            .find(|n| n.column == Column::Modified)
            .unwrap();
        assert_eq!(first.rect.min.y - b[0].rect.min.y, BRACKET_HEADER);
    }

    #[test]
    fn reference_groups_follow_the_plates_they_point_at() {
        let l = compute_layout(&sample(), &FilterState::default());
        let y = |name: &str| {
            l.nodes
                .iter()
                .find(|n| matches!(&n.key, LayoutKey::Symbol(id) if id.symbol == name))
                .unwrap()
                .rect
                .center()
                .y
        };
        // `user` points at `h` (top) and `f`; r1 points at `f` and `g` (lower).
        assert!(y("user") < y("caller"));
        assert!(y("caller") < y("other"));
    }

    fn mod_node(l: &SchematicLayout, name: &str) -> LayoutNode {
        l.nodes
            .iter()
            .find(|n| matches!(&n.key, LayoutKey::Symbol(id) if id.symbol == name))
            .unwrap()
            .clone()
    }

    fn edge_of<'a>(l: &'a SchematicLayout, from: &str, to: &str) -> &'a LayoutEdge {
        l.edges
            .iter()
            .find(|e| {
                matches!((&e.from, &e.to), (LayoutKey::Symbol(a), LayoutKey::Symbol(b))
                    if a.symbol == from && b.symbol == to)
            })
            .unwrap()
    }

    /// Three changed symbols in three files, so brackets never merge them.
    fn chain(
        links: &[(&str, &str)],
        extra: Vec<SymbolNode>,
        extra_edges: Vec<(&str, &str)>,
    ) -> BlastGraph {
        let m = NodeRole::Modified;
        let mut nodes: Vec<SymbolNode> = ["a", "b", "c"]
            .iter()
            .enumerate()
            .map(|(i, n)| node(&format!("{n}.rs"), n, 1 + i, m, Some(ChangeKind::Body)))
            .collect();
        nodes.extend(extra);
        let by_name = |n: &str| nodes.iter().find(|x| x.id.symbol == n).unwrap().clone();
        let edges = links
            .iter()
            .chain(extra_edges.iter())
            .map(|(f, t)| edge(&by_name(f), &by_name(t), RefConfidence::Qualified, 3))
            .collect();
        graph(nodes, edges, false)
    }

    #[test]
    fn changed_callers_sit_left_of_what_they_call() {
        // a calls b calls c: three sub-columns, level with each other.
        let g = chain(&[("a", "b"), ("b", "c")], Vec::new(), Vec::new());
        let l = compute_layout(&g, &FilterState::default());
        assert_clean(&l);
        let (a, b, c) = (mod_node(&l, "a"), mod_node(&l, "b"), mod_node(&l, "c"));
        assert!(a.rect.min.x < b.rect.min.x && b.rect.min.x < c.rect.min.x);
        assert_eq!(a.rect.center().y, b.rect.center().y);
        assert_eq!(b.rect.center().y, c.rect.center().y);
        assert!(l.nodes.iter().all(|n| n.column == Column::Modified));
        // Each hop is a plain four-point route out of the right side into the left side.
        for (from, to) in [("a", "b"), ("b", "c")] {
            let e = edge_of(&l, from, to);
            assert_eq!(e.points.len(), 4);
            assert_eq!(e.points[0].x, mod_node(&l, from).rect.max.x);
            assert_eq!(e.points[3].x, mod_node(&l, to).rect.min.x);
            assert_eq!(e.arrow_dir, vec2(1.0, 0.0));
        }
    }

    #[test]
    fn without_calls_between_changed_symbols_there_is_one_column() {
        let g = chain(&[], Vec::new(), Vec::new());
        let l = compute_layout(&g, &FilterState::default());
        assert_clean(&l);
        let xs: BTreeSet<u32> = l.nodes.iter().map(|n| n.rect.min.x.to_bits()).collect();
        assert_eq!(xs.len(), 1);
    }

    #[test]
    fn an_edge_that_skips_a_sub_column_crosses_it_through_the_nearest_gap() {
        let g = chain(
            &[("a", "b"), ("b", "c"), ("a", "c")],
            Vec::new(),
            Vec::new(),
        );
        let l = compute_layout(&g, &FilterState::default());
        assert_clean(&l);
        let e = edge_of(&l, "a", "c");
        assert_eq!(e.points.len(), 6);
        // b sits level with c, so the straight corridor is blocked: the edge crosses b's
        // sub-column just past b's bracket, not up at a band over the whole page.
        let crossing = e.points[2].y;
        assert_eq!(crossing, e.points[3].y);
        let b_bracket = l
            .brackets
            .iter()
            .find(|br| br.path == "b.rs")
            .map(|br| br.rect)
            .unwrap();
        assert!(crossing < b_bracket.min.y || crossing > b_bracket.max.y);
        assert!((crossing - b_bracket.center().y).abs() <= b_bracket.height() / 2.0 + BRACKET_GAP);
        assert_eq!(e.points[5].x, mod_node(&l, "c").rect.min.x);
        assert_eq!(e.arrow_dir, vec2(1.0, 0.0));
        // The plain hop into c shares c's trunk with the skipping edge.
        let hop = edge_of(&l, "b", "c");
        assert_eq!(hop.points[1].x, e.points[3].x);
    }

    #[test]
    fn a_reference_into_a_later_sub_column_takes_a_rail_too() {
        let m = NodeRole::Reference;
        let caller = node("r.rs", "caller", 5, m, None);
        let g = chain(
            &[("a", "b"), ("b", "c")],
            vec![caller],
            vec![("caller", "c")],
        );
        let l = compute_layout(&g, &FilterState::default());
        assert_clean(&l);
        let e = edge_of(&l, "caller", "c");
        assert_eq!(e.points.len(), 6);
        assert_eq!(e.points[0].x, mod_node(&l, "caller").rect.max.x);
        assert_eq!(e.points[5].x, mod_node(&l, "c").rect.min.x);
        assert_eq!(e.arrow_dir, vec2(1.0, 0.0));
    }

    #[test]
    fn a_test_of_an_earlier_sub_column_enters_it_from_the_right_along_a_rail() {
        let test = node("t.rs", "test_a", 5, NodeRole::Test, None);
        let g = chain(&[("a", "b"), ("b", "c")], vec![test], vec![("test_a", "a")]);
        let l = compute_layout(&g, &FilterState::default());
        assert_clean(&l);
        let e = edge_of(&l, "test_a", "a");
        assert_eq!(e.points.len(), 6);
        assert_eq!(e.points[0].x, mod_node(&l, "test_a").rect.min.x);
        assert_eq!(e.points[5].x, mod_node(&l, "a").rect.max.x);
        assert_eq!(e.arrow_dir, vec2(-1.0, 0.0));
    }

    #[test]
    fn a_cycle_ends_up_in_two_sub_columns_with_a_rail_back() {
        let g = chain(&[("a", "b"), ("b", "a")], Vec::new(), Vec::new());
        let l = compute_layout(&g, &FilterState::default());
        assert_clean(&l);
        let (a, b) = (mod_node(&l, "a"), mod_node(&l, "b"));
        assert!(a.rect.min.x < b.rect.min.x);
        assert_eq!(edge_of(&l, "a", "b").points.len(), 4);
        let back = edge_of(&l, "b", "a");
        assert_eq!(back.points.len(), 6);
        assert_eq!(back.points[5].x, a.rect.min.x);
    }

    #[test]
    fn a_long_chain_stops_at_the_layer_cap() {
        let m = NodeRole::Modified;
        let nodes: Vec<SymbolNode> = (0..9)
            .map(|i| {
                node(
                    &format!("f{i}.rs"),
                    &format!("s{i}"),
                    1,
                    m,
                    Some(ChangeKind::Body),
                )
            })
            .collect();
        let edges = nodes
            .windows(2)
            .map(|w| edge(&w[0], &w[1], RefConfidence::Qualified, 2))
            .collect();
        let l = compute_layout(&graph(nodes, edges, false), &FilterState::default());
        assert_clean(&l);
        let xs: BTreeSet<u32> = l.nodes.iter().map(|n| n.rect.min.x.to_bits()).collect();
        assert_eq!(xs.len(), MAX_MOD_LAYERS);
    }

    #[test]
    fn edges_to_the_same_target_share_one_trunk_and_entry_port() {
        let m = NodeRole::Modified;
        let f = node("a.rs", "f", 1, m, Some(ChangeKind::Body));
        let g = node("a.rs", "g", 20, m, Some(ChangeKind::Body));
        let refs: Vec<SymbolNode> = (0..5)
            .map(|i| {
                node(
                    "r.rs",
                    &format!("c{i}"),
                    10 * (i + 1),
                    NodeRole::Reference,
                    None,
                )
            })
            .collect();
        let mut edges: Vec<BlastEdge> = refs
            .iter()
            .map(|r| edge(r, &f, RefConfidence::NameOnly, 1))
            .collect();
        edges.push(edge(&refs[0], &g, RefConfidence::NameOnly, 2));
        let mut nodes = refs;
        nodes.push(f.clone());
        nodes.push(g.clone());
        let l = compute_layout(&graph(nodes, edges, false), &FilterState::default());
        assert_clean(&l);
        let f_key = LayoutKey::Symbol(f.id);
        let g_key = LayoutKey::Symbol(g.id);
        let f_edges: Vec<&LayoutEdge> = l.edges.iter().filter(|e| e.to == f_key).collect();
        let g_edges: Vec<&LayoutEdge> = l.edges.iter().filter(|e| e.to == g_key).collect();
        assert_eq!(f_edges.len(), 5);
        assert_eq!(g_edges.len(), 1);
        let f_lanes: BTreeSet<u32> = f_edges.iter().map(|e| e.points[1].x.to_bits()).collect();
        assert_eq!(f_lanes.len(), 1);
        let f_ports: BTreeSet<u32> = f_edges.iter().map(|e| e.points[3].y.to_bits()).collect();
        assert_eq!(f_ports.len(), 1);
        assert_ne!(f_edges[0].points[1].x, g_edges[0].points[1].x);
    }

    fn many_files() -> BlastGraph {
        let m = NodeRole::Modified;
        let mut nodes = Vec::new();
        for f in 0..5 {
            for s in 0..5 {
                nodes.push(node(
                    &format!("body{f}.rs"),
                    &format!("s{s}"),
                    1 + 10 * s,
                    m,
                    Some(ChangeKind::Body),
                ));
            }
        }
        nodes.push(node("risky.rs", "sig", 1, m, Some(ChangeKind::Signature)));
        nodes.push(node("gone.rs", "del", 1, m, Some(ChangeKind::Deleted)));
        let caller = node("r.rs", "caller", 1, NodeRole::Reference, None);
        let edges = vec![
            edge(&caller, &nodes[0], RefConfidence::NameOnly, 3),
            edge(&caller, &nodes[1], RefConfidence::Qualified, 4),
            edge(&caller, &nodes[25], RefConfidence::NameOnly, 5),
        ];
        nodes.push(caller);
        graph(nodes, edges, true)
    }

    #[test]
    fn many_changes_fold_quiet_files_but_not_risky_ones() {
        let g = many_files();
        let l = compute_layout(&g, &FilterState::default());
        assert_clean(&l);
        let groups: Vec<&LayoutNode> = l
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, LayoutNodeKind::FileGroup { .. }))
            .collect();
        assert_eq!(groups.len(), 5);
        let LayoutNodeKind::FileGroup {
            symbol_count,
            members,
            added,
            removed,
            ..
        } = &groups[0].kind
        else {
            unreachable!()
        };
        assert_eq!(
            (*symbol_count, members.len(), *added, *removed),
            (5, 5, 10, 5)
        );
        assert_eq!(groups[0].rect.height(), COMPACT_H);
        // The signature and deleted files stay expanded.
        assert_eq!(names(&l), ["caller", "del", "sig"]);
        // Two edges into one folded file merge into one, keeping the best confidence.
        let into_group: Vec<&LayoutEdge> = l
            .edges
            .iter()
            .filter(|e| e.to == LayoutKey::FileGroup("body0.rs".into()))
            .collect();
        assert_eq!(into_group.len(), 1);
        assert_eq!(into_group[0].confidence, RefConfidence::Qualified);
        assert_eq!(into_group[0].call_line, Some(4));
        assert_eq!(l.edges.len(), 2);

        // Opening a file shows its symbols again; folding by hand folds a risky one.
        let open = FilterState {
            expanded_files: BTreeSet::from(["body0.rs".to_string()]),
            ..FilterState::default()
        };
        let l = compute_layout(&g, &open);
        assert_clean(&l);
        assert_eq!(
            l.nodes
                .iter()
                .filter(|n| matches!(n.kind, LayoutNodeKind::FileGroup { .. }))
                .count(),
            4
        );
        assert_eq!(
            symbols_ref(&l)
                .iter()
                .filter(|s| s.starts_with('s'))
                .count(),
            5 + 1
        );
        let shut = FilterState {
            collapsed_files: BTreeSet::from(["risky.rs".to_string()]),
            ..FilterState::default()
        };
        let l = compute_layout(&g, &shut);
        assert!(l
            .nodes
            .iter()
            .any(|n| n.key == LayoutKey::FileGroup("risky.rs".into())));
        // Without the flag nothing folds.
        let mut g = many_files();
        g.auto_collapsed = false;
        let l = compute_layout(&g, &FilterState::default());
        assert!(l
            .nodes
            .iter()
            .all(|n| matches!(n.kind, LayoutNodeKind::Symbol(_))));
        assert_clean(&l);
    }

    #[test]
    fn verdict_filters_keep_the_risky_symbols_and_their_neighbors() {
        let g = sample();
        let with = |verdict| FilterState {
            verdict,
            ..FilterState::default()
        };
        assert_eq!(
            filtered(&g, with(VerdictFilter::SignatureBreaks)),
            ["caller", "f", "test_f", "user"]
        );
        assert_eq!(
            filtered(&g, with(VerdictFilter::DeletedWithRefs)),
            ["h", "user"]
        );
        // `f` has a test; `g` and `k` do not.
        assert_eq!(
            filtered(&g, with(VerdictFilter::Untested)),
            ["g", "k", "other"]
        );
        assert_eq!(
            filtered(&g, with(VerdictFilter::References)),
            ["caller", "f", "g", "h", "other", "user"]
        );
        assert_eq!(filtered(&g, with(VerdictFilter::All)).len(), 8);
        // Edges follow their nodes.
        let l = compute_layout(&g, &with(VerdictFilter::DeletedWithRefs));
        assert_eq!(l.edges.len(), 1);
        assert_clean(&l);
    }

    #[test]
    fn a_deleted_symbol_nobody_references_is_not_a_deleted_with_refs_hit() {
        let m = NodeRole::Modified;
        let gone = node("a.rs", "gone", 1, m, Some(ChangeKind::Deleted));
        let g = graph(vec![gone], vec![], false);
        let f = FilterState {
            verdict: VerdictFilter::DeletedWithRefs,
            ..FilterState::default()
        };
        let l = compute_layout(&g, &f);
        assert!(l.nodes.is_empty() && l.edges.is_empty());
        assert_eq!(l.bounds.min, Pos2::ZERO);
    }

    #[test]
    fn hide_tests_and_search_narrow_the_schematic() {
        let g = sample();
        let hidden = FilterState {
            hide_tests: true,
            ..FilterState::default()
        };
        let l = compute_layout(&g, &hidden);
        assert!(!symbols(&l).contains("test_f"));
        assert!(l.nodes.iter().all(|n| n.column != Column::Test));
        assert_eq!(l.edges.len(), 5);
        // Untested still sees the real tests when they are only hidden.
        let both = FilterState {
            hide_tests: true,
            verdict: VerdictFilter::SignatureBreaks,
            ..FilterState::default()
        };
        assert_eq!(filtered(&g, both), ["caller", "f", "user"]);

        let q = |s: &str| FilterState {
            query: s.into(),
            ..FilterState::default()
        };
        // A match keeps its neighbors: `caller` points at `f`, which `g` calls and tests cover.
        assert_eq!(filtered(&g, q("CALLER")), ["caller", "f"]);
        // A path matches too.
        assert_eq!(filtered(&g, q("b.rs")), ["h", "k", "user"]);
        assert!(filtered(&g, q("nothing")).is_empty());
        assert_eq!(filtered(&g, q("  ")).len(), 8);
        let combined = FilterState {
            query: "user".into(),
            verdict: VerdictFilter::DeletedWithRefs,
            ..FilterState::default()
        };
        assert_eq!(filtered(&g, combined), ["h", "user"]);
    }

    #[test]
    fn hide_tests_hides_modified_test_file_nodes_too() {
        let m = NodeRole::Modified;
        let prod = node("a.rs", "f", 1, m, Some(ChangeKind::Body));
        let mut test_file = node("a.test.tsx", "flush", 1, m, Some(ChangeKind::Added));
        test_file.is_test = true;
        let caller = node("r.rs", "caller", 1, NodeRole::Reference, None);
        let test_node = node("t.rs", "test_f", 1, NodeRole::Test, None);
        let edges = vec![
            edge(&caller, &prod, RefConfidence::NameOnly, 2),
            edge(&test_node, &prod, RefConfidence::Qualified, 2),
        ];
        let g = graph(vec![prod, test_file, caller, test_node], edges, false);
        let l = compute_layout(
            &g,
            &FilterState {
                hide_tests: true,
                ..FilterState::default()
            },
        );
        assert_eq!(
            symbols(&l),
            BTreeSet::from(["caller".to_string(), "f".to_string()])
        );
        assert!(l.nodes.iter().all(|n| !matches!(
            &n.kind,
            LayoutNodeKind::Symbol(s) if s.is_test
        )));
    }

    #[test]
    fn many_targets_never_share_a_trunk() {
        let m = NodeRole::Modified;
        let (mut nodes, mut edges) = (Vec::new(), Vec::new());
        for i in 0..60 {
            let target = node(
                &format!("a{i}.rs"),
                &format!("t{i}"),
                1,
                m,
                Some(ChangeKind::Body),
            );
            let caller = node(
                &format!("r{i}.rs"),
                &format!("c{i}"),
                1,
                NodeRole::Reference,
                None,
            );
            edges.push(edge(&caller, &target, RefConfidence::Qualified, 2));
            nodes.push(target);
            nodes.push(caller);
        }
        let l = compute_layout(&graph(nodes, edges, false), &FilterState::default());
        assert_clean(&l);
        assert_trunks_apart(&l);
        // Each caller sits near its target (a taller caller plate drifts a little further down
        // each row), so short trunks reuse a few lanes and the channel stays its compact width
        // instead of a curtain of 60 lanes.
        let lanes: BTreeSet<u32> = l.edges.iter().map(|e| e.points[1].x.to_bits()).collect();
        assert!(lanes.len() <= 3, "{} lanes", lanes.len());
        let x = |c: Column| l.nodes.iter().find(|n| n.column == c).map(|n| n.rect.min.x);
        assert_eq!(
            x(Column::Modified),
            x(Column::Reference).map(|r| r + PLATE_W + CHANNEL)
        );
    }

    /// Vertical runs of different targets on one x never overlap or touch down the page.
    fn assert_trunks_apart(l: &SchematicLayout) {
        let mut runs: Vec<(u32, f32, f32, &LayoutKey)> = Vec::new();
        for e in &l.edges {
            for w in e.points.windows(2) {
                if w[0].x == w[1].x && w[0].y != w[1].y {
                    let (a, b) = (w[0].y.min(w[1].y), w[0].y.max(w[1].y));
                    runs.push((w[0].x.to_bits(), a, b, &e.to));
                }
            }
        }
        for (i, a) in runs.iter().enumerate() {
            for b in &runs[i + 1..] {
                if a.0 == b.0 && a.3 != b.3 {
                    assert!(
                        a.2 + TRUNK_GAP <= b.1 || b.2 + TRUNK_GAP <= a.1,
                        "trunks of {:?} and {:?} share x {} over {}..{} and {}..{}",
                        a.3,
                        b.3,
                        f32::from_bits(a.0),
                        a.1,
                        a.2,
                        b.1,
                        b.2
                    );
                }
            }
        }
    }

    #[test]
    fn crossing_references_get_their_own_trunks_and_stay_readable() {
        // Every caller points at the target opposite it down the page, so every span overlaps:
        // trunks must split into distinct lanes, each still one line per target.
        let m = NodeRole::Modified;
        let (mut nodes, mut edges) = (Vec::new(), Vec::new());
        let n = 12;
        let targets: Vec<SymbolNode> = (0..n)
            .map(|i| {
                node(
                    "a.rs",
                    &format!("t{i:02}"),
                    10 * (i + 1),
                    m,
                    Some(ChangeKind::Body),
                )
            })
            .collect();
        for i in 0..n {
            for j in [i, n - 1 - i] {
                let caller = node(
                    &format!("r{i:02}.rs"),
                    &format!("c{i:02}"),
                    1,
                    NodeRole::Reference,
                    None,
                );
                edges.push(edge(&caller, &targets[j], RefConfidence::Qualified, 2));
                nodes.push(caller);
            }
        }
        nodes.extend(targets);
        let l = compute_layout(&graph(nodes, edges, false), &FilterState::default());
        assert_clean(&l);
        assert_trunks_apart(&l);
        for t in l.nodes.iter().filter(|n| n.column == Column::Modified) {
            let into: BTreeSet<u32> = l
                .edges
                .iter()
                .filter(|e| e.to == t.key)
                .map(|e| e.points[1].x.to_bits())
                .collect();
            assert!(into.len() <= 1, "{:?} has {} trunks", t.key, into.len());
        }
    }

    #[test]
    fn rails_whose_spans_touch_take_separate_rows() {
        // a → b → c and d → e → f: two chains, each with a skip edge over the same channels, so
        // their rails cannot share a row.
        let m = NodeRole::Modified;
        let extra = ["d", "e", "f"]
            .iter()
            .enumerate()
            .map(|(i, n)| node(&format!("{n}.rs"), n, 1 + i, m, Some(ChangeKind::Body)))
            .collect();
        let g = chain(
            &[("a", "b"), ("b", "c"), ("a", "c")],
            extra,
            vec![("d", "e"), ("e", "f"), ("d", "f")],
        );
        let l = compute_layout(&g, &FilterState::default());
        assert_clean(&l);
        assert_trunks_apart(&l);
        let rail = |from: &str, to: &str| edge_of(&l, from, to).points[2].y;
        assert_ne!(rail("a", "c"), rail("d", "f"));
    }
}
