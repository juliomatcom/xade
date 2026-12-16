//! Tabbed-pane layout model: panes hold tabs, a binary split tree places the panes.
//!
//! Pure data, no UI: `LayoutNode` divides an area into pane rects, infers a tree from free-floating
//! window rects (`from_rects`) and `WorkspaceLayout` keeps panes, tree, focus and maximize
//! consistent.

use egui::{pos2, Rect};

use super::WindowKind;

pub const MIN_SPLIT_RATIO: f32 = 0.15;
pub const MAX_SPLIT_RATIO: f32 = 0.85;
/// How far two rects may overlap along an axis and still count as cleanly separated.
const CLEAN_CUT_TOLERANCE: f32 = 2.0;
/// Gaps closer than this are equal when picking the most balanced cut.
const GAP_EPS: f32 = 0.5;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PaneId(pub u64);

/// `Horizontal` places panes left | right, `Vertical` top / bottom.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SplitDir {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspacePane {
    pub id: PaneId,
    pub tabs: Vec<WindowKind>,
    pub active: usize,
    pub collapsed: bool,
    pub window_rect: Option<Rect>,
    pub apply_rect: Option<Rect>,
}

impl WorkspacePane {
    fn new(id: PaneId, kind: WindowKind) -> Self {
        Self {
            id,
            tabs: vec![kind],
            active: 0,
            collapsed: false,
            window_rect: None,
            apply_rect: None,
        }
    }

    pub fn active_tab(&self) -> Option<WindowKind> {
        self.tabs.get(self.active).copied()
    }

    /// Removes `kind`, keeping the same tab active unless it was the one removed.
    fn remove_tab(&mut self, kind: WindowKind) -> bool {
        let Some(i) = self.tabs.iter().position(|k| *k == kind) else {
            return false;
        };
        self.tabs.remove(i);
        if i < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        true
    }
}

/// The gap between the two children of a split, where its drag handle lives.
#[derive(Clone, Debug, PartialEq)]
pub struct SplitterHandle {
    /// Route from the root: `false` = first child, `true` = second.
    pub path: Vec<bool>,
    pub axis: SplitAxis,
    pub rect: Rect,
    pub parent_rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayoutNode {
    Leaf(PaneId),
    /// `ratio` is the share of the space (minus the gap) given to `first`.
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<LayoutNode>,
        second: Box<LayoutNode>,
    },
}

fn clamp_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
    } else {
        0.5
    }
}

/// Splits `area` into the two child rects; the gap between them is never negative in size.
fn split_area(area: Rect, axis: SplitAxis, ratio: f32, gap: f32) -> (Rect, Rect) {
    let gap = gap.max(0.0);
    let ratio = clamp_ratio(ratio);
    match axis {
        SplitAxis::Horizontal => {
            let first_w = (area.width() - gap).max(0.0) * ratio;
            let first_right = area.min.x + first_w;
            let second_left = (first_right + gap).min(area.max.x.max(first_right));
            (
                Rect::from_min_max(area.min, pos2(first_right, area.max.y)),
                Rect::from_min_max(
                    pos2(second_left, area.min.y),
                    pos2(area.max.x.max(second_left), area.max.y),
                ),
            )
        }
        SplitAxis::Vertical => {
            let first_h = (area.height() - gap).max(0.0) * ratio;
            let first_bottom = area.min.y + first_h;
            let second_top = (first_bottom + gap).min(area.max.y.max(first_bottom));
            (
                Rect::from_min_max(area.min, pos2(area.max.x, first_bottom)),
                Rect::from_min_max(
                    pos2(area.min.x, second_top),
                    pos2(area.max.x, area.max.y.max(second_top)),
                ),
            )
        }
    }
}

fn span(r: Rect, axis: SplitAxis) -> (f32, f32) {
    match axis {
        SplitAxis::Horizontal => (r.min.x, r.max.x),
        SplitAxis::Vertical => (r.min.y, r.max.y),
    }
}

fn center(r: Rect, axis: SplitAxis) -> f32 {
    let (lo, hi) = span(r, axis);
    (lo + hi) / 2.0
}

/// A cut before `sorted[k]`: `gap` is the free space between the two sides (negative when they
/// overlap).
#[derive(Clone, Copy)]
struct Cut {
    axis: SplitAxis,
    k: usize,
    gap: f32,
}

/// True when `new` should replace `old`: a bigger gap wins, equal gaps go to the more balanced cut.
fn better_cut(new: &Cut, old: &Cut, n: usize) -> bool {
    if new.gap > old.gap + GAP_EPS {
        return true;
    }
    if new.gap < old.gap - GAP_EPS {
        return false;
    }
    new.k.abs_diff(n - new.k) < old.k.abs_diff(n - old.k)
}

fn sorted_along(panes: &[(PaneId, Rect)], axis: SplitAxis) -> Vec<(PaneId, Rect)> {
    let mut sorted = panes.to_vec();
    sorted.sort_by(|a, b| {
        center(a.1, axis)
            .total_cmp(&center(b.1, axis))
            .then(a.0 .0.cmp(&b.0 .0))
    });
    sorted
}

/// The best cut with no overlap between the sides, if one exists on `axis`.
fn clean_cut(sorted: &[(PaneId, Rect)], axis: SplitAxis) -> Option<Cut> {
    let n = sorted.len();
    let mut suffix_min = vec![f32::INFINITY; n + 1];
    for i in (0..n).rev() {
        suffix_min[i] = suffix_min[i + 1].min(span(sorted[i].1, axis).0);
    }
    let mut prefix_max = f32::NEG_INFINITY;
    let mut best: Option<Cut> = None;
    for k in 1..n {
        prefix_max = prefix_max.max(span(sorted[k - 1].1, axis).1);
        let cut = Cut {
            axis,
            k,
            gap: suffix_min[k] - prefix_max,
        };
        if cut.gap >= -CLEAN_CUT_TOLERANCE && best.is_none_or(|b| better_cut(&cut, &b, n)) {
            best = Some(cut);
        }
    }
    best
}

/// The widest jump between consecutive centers on `axis`, for rects that all overlap.
fn center_cut(sorted: &[(PaneId, Rect)], axis: SplitAxis) -> Cut {
    let n = sorted.len();
    let mut best = Cut {
        axis,
        k: 1,
        gap: center(sorted[1].1, axis) - center(sorted[0].1, axis),
    };
    for k in 2..n {
        let cut = Cut {
            axis,
            k,
            gap: center(sorted[k].1, axis) - center(sorted[k - 1].1, axis),
        };
        if better_cut(&cut, &best, n) {
            best = cut;
        }
    }
    best
}

fn center_spread(sorted: &[(PaneId, Rect)], axis: SplitAxis) -> f32 {
    match (sorted.first(), sorted.last()) {
        (Some(a), Some(b)) => center(b.1, axis) - center(a.1, axis),
        _ => 0.0,
    }
}

/// Splits `panes` (at least two) in two along the best axis; returns the axis, the panes sorted
/// along it and the cut index.
fn choose_cut(panes: &[(PaneId, Rect)]) -> (SplitAxis, Vec<(PaneId, Rect)>, usize) {
    let n = panes.len();
    let by_x = sorted_along(panes, SplitAxis::Horizontal);
    let by_y = sorted_along(panes, SplitAxis::Vertical);
    let x_cut = clean_cut(&by_x, SplitAxis::Horizontal);
    let y_cut = clean_cut(&by_y, SplitAxis::Vertical);
    let clean = match (x_cut, y_cut) {
        (Some(x), Some(y)) => Some(if better_cut(&y, &x, n) { y } else { x }),
        (x, y) => x.or(y),
    };
    if let Some(cut) = clean {
        let sorted = match cut.axis {
            SplitAxis::Horizontal => by_x,
            SplitAxis::Vertical => by_y,
        };
        return (cut.axis, sorted, cut.k);
    }
    let x_spread = center_spread(&by_x, SplitAxis::Horizontal);
    let y_spread = center_spread(&by_y, SplitAxis::Vertical);
    if y_spread > x_spread {
        let cut = center_cut(&by_y, SplitAxis::Vertical);
        (cut.axis, by_y, cut.k)
    } else {
        let cut = center_cut(&by_x, SplitAxis::Horizontal);
        (cut.axis, by_x, cut.k)
    }
}

fn bounds(panes: &[(PaneId, Rect)], axis: SplitAxis) -> (f32, f32) {
    panes
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
            let (a, b) = span(p.1, axis);
            (lo.min(a), hi.max(b))
        })
}

/// First's share of the two sides' combined extent; equals the ratio `rects` would use.
fn inferred_ratio(first: &[(PaneId, Rect)], second: &[(PaneId, Rect)], axis: SplitAxis) -> f32 {
    let (first_lo, first_hi) = bounds(first, axis);
    let (second_lo, second_hi) = bounds(second, axis);
    let first_len = first_hi - first_lo;
    let second_len = second_hi - second_lo;
    let total = first_len + second_len;
    if total > 0.0 && total.is_finite() {
        clamp_ratio(first_len / total)
    } else {
        0.5
    }
}

fn build_from_rects(panes: &[(PaneId, Rect)]) -> LayoutNode {
    if let [(id, _)] = panes {
        return LayoutNode::Leaf(*id);
    }
    let (axis, sorted, k) = choose_cut(panes);
    let (first, second) = sorted.split_at(k);
    LayoutNode::Split {
        axis,
        ratio: inferred_ratio(first, second, axis),
        first: Box::new(build_from_rects(first)),
        second: Box::new(build_from_rects(second)),
    }
}

impl LayoutNode {
    /// Each pane's rect: every split gives `first` its ratio of `area` minus `gap`.
    pub fn rects(&self, area: Rect, gap: f32) -> Vec<(PaneId, Rect)> {
        let mut out = Vec::new();
        self.collect_rects(area, gap, &mut out);
        out
    }

    fn collect_rects(&self, area: Rect, gap: f32, out: &mut Vec<(PaneId, Rect)>) {
        match self {
            LayoutNode::Leaf(id) => out.push((*id, area)),
            LayoutNode::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let (a, b) = split_area(area, *axis, *ratio, gap);
                first.collect_rects(a, gap, out);
                second.collect_rects(b, gap, out);
            }
        }
    }

    /// The gap rect of every split, outermost first.
    pub fn splitters(&self, area: Rect, gap: f32) -> Vec<SplitterHandle> {
        let mut out = Vec::new();
        self.collect_splitters(area, gap, &mut Vec::new(), &mut out);
        out
    }

    fn collect_splitters(
        &self,
        area: Rect,
        gap: f32,
        path: &mut Vec<bool>,
        out: &mut Vec<SplitterHandle>,
    ) {
        let LayoutNode::Split {
            axis,
            ratio,
            first,
            second,
        } = self
        else {
            return;
        };
        let (a, b) = split_area(area, *axis, *ratio, gap);
        let rect = match axis {
            SplitAxis::Horizontal => {
                Rect::from_min_max(pos2(a.max.x, area.min.y), pos2(b.min.x, area.max.y))
            }
            SplitAxis::Vertical => {
                Rect::from_min_max(pos2(area.min.x, a.max.y), pos2(area.max.x, b.min.y))
            }
        };
        out.push(SplitterHandle {
            path: path.clone(),
            axis: *axis,
            rect,
            parent_rect: area,
        });
        path.push(false);
        first.collect_splitters(a, gap, path, out);
        path.pop();
        path.push(true);
        second.collect_splitters(b, gap, path, out);
        path.pop();
    }

    /// Sets the ratio of the split at `path`; false when `path` does not end at a split.
    pub fn set_ratio_at(&mut self, path: &[bool], ratio: f32) -> bool {
        if !ratio.is_finite() {
            return false;
        }
        match (self, path.split_first()) {
            (LayoutNode::Split { ratio: r, .. }, None) => {
                *r = clamp_ratio(ratio);
                true
            }
            (LayoutNode::Split { first, second, .. }, Some((&to_second, rest))) => {
                let child = if to_second { second } else { first };
                child.set_ratio_at(rest, ratio)
            }
            (LayoutNode::Leaf(_), _) => false,
        }
    }

    /// Replaces `Leaf(target)` with a split holding `target` and `new_pane`; `ratio` is `first`'s
    /// share, so `Left` and `Up` put the new pane in `first`. False when `target` is missing or
    /// `new_pane` is already in the tree.
    pub fn split_pane(
        &mut self,
        target: PaneId,
        new_pane: PaneId,
        dir: SplitDir,
        ratio: f32,
    ) -> bool {
        if self.contains(new_pane) || !self.contains(target) {
            return false;
        }
        self.split_leaf(target, new_pane, dir, clamp_ratio(ratio))
    }

    fn split_leaf(&mut self, target: PaneId, new_pane: PaneId, dir: SplitDir, ratio: f32) -> bool {
        match self {
            LayoutNode::Leaf(id) if *id == target => {
                let (axis, new_first) = match dir {
                    SplitDir::Left => (SplitAxis::Horizontal, true),
                    SplitDir::Right => (SplitAxis::Horizontal, false),
                    SplitDir::Up => (SplitAxis::Vertical, true),
                    SplitDir::Down => (SplitAxis::Vertical, false),
                };
                let (first, second) = if new_first {
                    (new_pane, target)
                } else {
                    (target, new_pane)
                };
                *self = LayoutNode::Split {
                    axis,
                    ratio,
                    first: Box::new(LayoutNode::Leaf(first)),
                    second: Box::new(LayoutNode::Leaf(second)),
                };
                true
            }
            LayoutNode::Leaf(_) => false,
            LayoutNode::Split { first, second, .. } => {
                first.split_leaf(target, new_pane, dir, ratio)
                    || second.split_leaf(target, new_pane, dir, ratio)
            }
        }
    }

    /// Removes `Leaf(target)`; its sibling takes the parent's place and keeps its own ratios.
    pub fn remove_pane(node: Option<LayoutNode>, target: PaneId) -> Option<LayoutNode> {
        match node? {
            LayoutNode::Leaf(id) if id == target => None,
            leaf @ LayoutNode::Leaf(_) => Some(leaf),
            LayoutNode::Split {
                axis,
                ratio,
                first,
                second,
            } => match (
                Self::remove_pane(Some(*first), target),
                Self::remove_pane(Some(*second), target),
            ) {
                (Some(first), Some(second)) => Some(LayoutNode::Split {
                    axis,
                    ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (only, None) | (None, only) => only,
            },
        }
    }

    pub fn contains(&self, target: PaneId) -> bool {
        match self {
            LayoutNode::Leaf(id) => *id == target,
            LayoutNode::Split { first, second, .. } => {
                first.contains(target) || second.contains(target)
            }
        }
    }

    /// Leaves in order, `first` before `second`.
    pub fn pane_ids(&self) -> Vec<PaneId> {
        match self {
            LayoutNode::Leaf(id) => vec![*id],
            LayoutNode::Split { first, second, .. } => {
                let mut ids = first.pane_ids();
                ids.extend(second.pane_ids());
                ids
            }
        }
    }

    /// Infers the tree that reproduces where free-floating panes sit, so tiling keeps positions:
    /// cuts through free space where it can, else at the widest jump between centers.
    pub fn from_rects(panes: &[(PaneId, Rect)]) -> Option<LayoutNode> {
        if panes.is_empty() {
            None
        } else {
            Some(build_from_rects(panes))
        }
    }

    /// `(pane, rect, collapsed)`. With a maximized pane, the others shrink to header columns on top
    /// and it fills the area below, as `tiling::layout` does for single windows.
    pub fn layout_with_maximize(
        &self,
        area: Rect,
        gap: f32,
        header_height: f32,
        maximized: Option<PaneId>,
    ) -> Vec<(PaneId, Rect, bool)> {
        let ids = self.pane_ids();
        let Some(m) = maximized.filter(|m| ids.contains(m)) else {
            return self
                .rects(area, gap)
                .into_iter()
                .map(|(id, r)| (id, r, false))
                .collect();
        };
        if ids.len() == 1 {
            return vec![(m, area, false)];
        }
        let gap = gap.max(0.0);
        let strip_bottom = (area.min.y + header_height.max(0.0)).min(area.max.y);
        let body_top = (strip_bottom + gap).min(area.max.y);
        let body = Rect::from_min_max(pos2(area.min.x, body_top), area.max);
        let heads = ids.len() - 1;
        let head_w = ((area.width() - gap * (heads as f32 - 1.0)) / heads as f32).max(0.0);
        let mut next = 0;
        ids.into_iter()
            .map(|id| {
                if id == m {
                    return (id, body, false);
                }
                let left = area.min.x + next as f32 * (head_w + gap);
                next += 1;
                let head =
                    Rect::from_min_max(pos2(left, area.min.y), pos2(left + head_w, strip_bottom));
                (id, head, true)
            })
            .collect()
    }
}

/// All panes, the tree that places them, and focus. Methods keep these invariants: no empty pane,
/// `active < tabs.len()`, every `WindowKind` in one pane only, tree leaves are exactly the pane
/// ids, and `focused_pane` is `Some` of an existing pane iff there are panes.
#[derive(Default, Debug)]
pub struct WorkspaceLayout {
    pub panes: Vec<WorkspacePane>,
    pub tree: Option<LayoutNode>,
    pub focused_pane: Option<PaneId>,
    pub maximized_pane: Option<PaneId>,
    /// Bumped whenever the tree changes, so tiling knows to re-apply the rects.
    pub tree_rev: u64,
    next_pane_id: u64,
}

impl WorkspaceLayout {
    pub fn is_empty(&self) -> bool {
        self.panes.is_empty()
    }

    pub fn all_kinds(&self) -> impl Iterator<Item = WindowKind> + '_ {
        self.panes.iter().flat_map(|p| p.tabs.iter().copied())
    }

    pub fn contains_kind(&self, kind: WindowKind) -> bool {
        self.pane_of(kind).is_some()
    }

    pub fn pane(&self, id: PaneId) -> Option<&WorkspacePane> {
        self.panes.iter().find(|p| p.id == id)
    }

    pub fn pane_mut(&mut self, id: PaneId) -> Option<&mut WorkspacePane> {
        self.panes.iter_mut().find(|p| p.id == id)
    }

    pub fn pane_of(&self, kind: WindowKind) -> Option<PaneId> {
        self.panes
            .iter()
            .find(|p| p.tabs.contains(&kind))
            .map(|p| p.id)
    }

    pub fn focused_kind(&self) -> Option<WindowKind> {
        self.pane(self.focused_pane?)?.active_tab()
    }

    fn alloc_id(&mut self) -> PaneId {
        let id = PaneId(self.next_pane_id);
        self.next_pane_id += 1;
        id
    }

    /// The pane new windows attach to: the focused one, else the newest.
    fn target_pane(&self) -> Option<PaneId> {
        self.focused_pane
            .filter(|id| self.pane(*id).is_some())
            .or_else(|| self.panes.last().map(|p| p.id))
    }

    fn create_first_pane(&mut self, kind: WindowKind) -> PaneId {
        let id = self.alloc_id();
        self.panes.push(WorkspacePane::new(id, kind));
        self.tree = Some(LayoutNode::Leaf(id));
        self.tree_rev += 1;
        self.focused_pane = Some(id);
        id
    }

    /// Removes a pane from `panes` and the tree; focus moves to the newest pane if it had it.
    fn drop_pane(&mut self, id: PaneId) {
        self.panes.retain(|p| p.id != id);
        self.tree = LayoutNode::remove_pane(self.tree.take(), id);
        self.tree_rev += 1;
        if self.maximized_pane == Some(id) {
            self.maximized_pane = None;
        }
        if self.focused_pane == Some(id) {
            self.focused_pane = self.panes.last().map(|p| p.id);
        }
    }

    /// Adds a new pane holding `kind` beside `target` and focuses it.
    fn split_new_pane(&mut self, target: PaneId, kind: WindowKind, dir: SplitDir) -> PaneId {
        let id = self.alloc_id();
        let split = match &mut self.tree {
            Some(tree) => tree.split_pane(target, id, dir, 0.5),
            None => false,
        };
        if !split {
            // The tree lost track of `target`; rebuild it so the invariants hold.
            let mut ids: Vec<PaneId> = self.panes.iter().map(|p| p.id).collect();
            ids.push(id);
            self.tree = chain(&ids);
        }
        self.tree_rev += 1;
        self.panes.push(WorkspacePane::new(id, kind));
        self.focused_pane = Some(id);
        self.maximized_pane = None;
        id
    }

    /// Right for a wide pane or one with no known rect, Down for a tall one.
    /// The direction a pane splits toward by default: right, or down when it is tall.
    pub fn default_dir(&self, pane: PaneId) -> SplitDir {
        match self.pane(pane).and_then(|p| p.window_rect) {
            Some(r) if r.width() < r.height() => SplitDir::Down,
            _ => SplitDir::Right,
        }
    }

    /// Inserts `kind` as a tab of `pane` at `at` (clamped), keeping the active tab unless
    /// `activate`. For restoring saved panes tab by tab.
    pub fn insert_tab_at(
        &mut self,
        pane: PaneId,
        kind: WindowKind,
        at: usize,
        activate: bool,
    ) -> bool {
        if self.contains_kind(kind) {
            return false;
        }
        let Some(p) = self.pane_mut(pane) else {
            return false;
        };
        let at = at.min(p.tabs.len());
        p.tabs.insert(at, kind);
        if activate {
            p.active = at;
        } else if at <= p.active && p.tabs.len() > 1 {
            p.active += 1;
        }
        true
    }

    /// Adds a pane holding `kind` without placing it in the tree; the caller must `set_tree`
    /// right after. Focus moves to it only when it is the first pane.
    pub fn push_pane(&mut self, kind: WindowKind) -> PaneId {
        if self.panes.is_empty() {
            return self.create_first_pane(kind);
        }
        let id = self.alloc_id();
        self.panes.push(WorkspacePane::new(id, kind));
        id
    }

    /// Shows `kind`: an open one is activated where it is, a new one becomes the active tab of the
    /// focused pane (or the first pane).
    pub fn add_tab(&mut self, kind: WindowKind) -> PaneId {
        if let Some(id) = self.pane_of(kind) {
            if let Some(pane) = self.pane_mut(id) {
                pane.active = pane.tabs.iter().position(|k| *k == kind).unwrap_or(0);
            }
            self.focused_pane = Some(id);
            return id;
        }
        let Some(id) = self.target_pane() else {
            return self.create_first_pane(kind);
        };
        if let Some(pane) = self.pane_mut(id) {
            pane.tabs.push(kind);
            pane.active = pane.tabs.len() - 1;
        }
        self.focused_pane = Some(id);
        id
    }

    /// Shows `kind` in a pane of its own, split from the focused pane toward `dir`. A kind that is
    /// already alone in its pane is only focused.
    pub fn open_in_new_window(&mut self, kind: WindowKind, dir: Option<SplitDir>) -> PaneId {
        if let Some(from) = self.pane_of(kind) {
            let alone = self.pane(from).is_none_or(|p| p.tabs.len() < 2);
            if alone {
                self.focused_pane = Some(from);
                return from;
            }
            let dir = dir.unwrap_or_else(|| self.default_dir(from));
            return self.move_tab_to_new_window(from, kind, dir).unwrap_or(from);
        }
        let Some(target) = self.target_pane() else {
            return self.create_first_pane(kind);
        };
        let dir = dir.unwrap_or_else(|| self.default_dir(target));
        self.split_new_pane(target, kind, dir)
    }

    /// Detaches `kind` from a pane with at least two tabs into a new pane split toward `dir`.
    pub fn move_tab_to_new_window(
        &mut self,
        from: PaneId,
        kind: WindowKind,
        dir: SplitDir,
    ) -> Option<PaneId> {
        let pane = self.pane_mut(from)?;
        if pane.tabs.len() < 2 || !pane.remove_tab(kind) {
            return None;
        }
        Some(self.split_new_pane(from, kind, dir))
    }

    /// Moves `kind` into a new pane split from `target` toward `dir`. Within one pane this is
    /// `move_tab_to_new_window` (needs two tabs); from another pane the source closes if it
    /// loses its last tab.
    pub fn move_tab_to_split(
        &mut self,
        from: PaneId,
        kind: WindowKind,
        target: PaneId,
        dir: SplitDir,
    ) -> Option<PaneId> {
        if from == target {
            return self.move_tab_to_new_window(from, kind, dir);
        }
        self.pane(target)?;
        let source_empty = {
            let pane = self.pane_mut(from)?;
            pane.remove_tab(kind).then_some(pane.tabs.is_empty())?
        };
        if source_empty {
            self.drop_pane(from);
        }
        Some(self.split_new_pane(target, kind, dir))
    }

    /// Moves `kind` into pane `to` at `insert_at` (counted after `kind` left its pane; `None` or
    /// past the end appends) and activates it. `from == to` reorders. A source left empty closes.
    pub fn move_tab_to_pane(
        &mut self,
        from: PaneId,
        kind: WindowKind,
        to: PaneId,
        insert_at: Option<usize>,
    ) -> bool {
        if self.pane(to).is_none() || !self.pane(from).is_some_and(|p| p.tabs.contains(&kind)) {
            return false;
        }
        let source_empty = match self.pane_mut(from) {
            Some(pane) => pane.remove_tab(kind) && pane.tabs.is_empty(),
            None => return false,
        };
        if source_empty && from != to {
            self.drop_pane(from);
        }
        let Some(dest) = self.pane_mut(to) else {
            return false;
        };
        let at = insert_at.unwrap_or(dest.tabs.len()).min(dest.tabs.len());
        dest.tabs.insert(at, kind);
        dest.active = at;
        self.focused_pane = Some(to);
        true
    }

    /// Closes `kind`; a pane left empty closes with it.
    pub fn remove_kind(&mut self, kind: WindowKind) -> bool {
        let Some(id) = self.pane_of(kind) else {
            return false;
        };
        let empty = match self.pane_mut(id) {
            Some(pane) => pane.remove_tab(kind) && pane.tabs.is_empty(),
            None => return false,
        };
        if empty {
            self.drop_pane(id);
        }
        true
    }

    pub fn focus_pane(&mut self, id: PaneId) -> bool {
        if self.pane(id).is_none() {
            return false;
        }
        self.focused_pane = Some(id);
        true
    }

    /// Activates tab `idx` of a pane and focuses the pane.
    pub fn focus_tab_index(&mut self, pane_id: PaneId, idx: usize) -> Option<WindowKind> {
        let pane = self.pane_mut(pane_id)?;
        let kind = *pane.tabs.get(idx)?;
        pane.active = idx;
        self.focused_pane = Some(pane_id);
        Some(kind)
    }

    /// Activates the tab `delta` steps from the active one, wrapping around.
    pub fn cycle_tab(&mut self, pane_id: PaneId, delta: isize) -> Option<WindowKind> {
        let pane = self.pane(pane_id)?;
        let n = isize::try_from(pane.tabs.len()).ok().filter(|n| *n > 0)?;
        let active = isize::try_from(pane.active).ok()?;
        let next = (active + delta.rem_euclid(n)).rem_euclid(n);
        self.focus_tab_index(pane_id, usize::try_from(next).ok()?)
    }

    /// Rebuilds the tree from where the panes sit. Keeps the tree when a pane has no rect yet, or
    /// while a pane is maximized (the other panes' rects are then header strips).
    pub fn rebuild_tree_from_rects(&mut self) {
        if self.maximized_pane.is_some() {
            return;
        }
        let rects: Option<Vec<(PaneId, Rect)>> = self
            .panes
            .iter()
            .map(|p| p.window_rect.map(|r| (p.id, r)))
            .collect();
        if let Some(tree) = rects.as_deref().and_then(LayoutNode::from_rects) {
            self.tree = Some(tree);
            self.tree_rev += 1;
        }
    }

    /// Sets the ratio of the split at `path` (a splitter drag).
    pub fn set_split_ratio(&mut self, path: &[bool], ratio: f32) -> bool {
        let set = self
            .tree
            .as_mut()
            .is_some_and(|t| t.set_ratio_at(path, ratio));
        if set {
            self.tree_rev += 1;
        }
        set
    }

    /// Replaces the tree, e.g. when a restore finishes placing panes.
    pub fn set_tree(&mut self, tree: Option<LayoutNode>) {
        self.tree = tree;
        self.tree_rev += 1;
    }
}

/// Equal-width horizontal chain of the panes, `None` when there are none.
fn chain(ids: &[PaneId]) -> Option<LayoutNode> {
    match ids {
        [] => None,
        [only] => Some(LayoutNode::Leaf(*only)),
        [first, rest @ ..] => Some(LayoutNode::Split {
            axis: SplitAxis::Horizontal,
            ratio: clamp_ratio(1.0 / ids.len() as f32),
            first: Box::new(LayoutNode::Leaf(*first)),
            second: Box::new(chain(rest)?),
        }),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use xade_core::{MultiSessionId, SessionId};

    const GAP: f32 = 6.0;

    fn area() -> Rect {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 800.0))
    }

    fn leaf(n: u64) -> Box<LayoutNode> {
        Box::new(LayoutNode::Leaf(PaneId(n)))
    }

    fn split(
        axis: SplitAxis,
        ratio: f32,
        a: Box<LayoutNode>,
        b: Box<LayoutNode>,
    ) -> Box<LayoutNode> {
        Box::new(LayoutNode::Split {
            axis,
            ratio,
            first: a,
            second: b,
        })
    }

    fn session() -> WindowKind {
        WindowKind::Session(SessionId(uuid::Uuid::new_v4()))
    }

    fn multi() -> WindowKind {
        WindowKind::MultiSession(MultiSessionId(uuid::Uuid::new_v4()))
    }

    /// Same shape and axes, ratios within `eps`.
    fn same_shape(a: &LayoutNode, b: &LayoutNode, eps: f32) -> bool {
        match (a, b) {
            (LayoutNode::Leaf(x), LayoutNode::Leaf(y)) => x == y,
            (
                LayoutNode::Split {
                    axis: a1,
                    ratio: r1,
                    first: f1,
                    second: s1,
                },
                LayoutNode::Split {
                    axis: a2,
                    ratio: r2,
                    first: f2,
                    second: s2,
                },
            ) => {
                a1 == a2
                    && (r1 - r2).abs() <= eps
                    && same_shape(f1, f2, eps)
                    && same_shape(s1, s2, eps)
            }
            _ => false,
        }
    }

    fn sorted_ids(tree: &LayoutNode) -> Vec<u64> {
        let mut ids: Vec<u64> = tree.pane_ids().iter().map(|p| p.0).collect();
        ids.sort_unstable();
        ids
    }

    fn assert_invariants(l: &WorkspaceLayout) {
        for p in &l.panes {
            assert!(!p.tabs.is_empty(), "empty pane {:?}", p.id);
            assert!(p.active < p.tabs.len(), "active out of range in {:?}", p.id);
        }
        let mut kinds: Vec<WindowKind> = l.all_kinds().collect();
        let total = kinds.len();
        kinds.dedup();
        assert_eq!(kinds.len(), total);
        let mut pane_ids: Vec<u64> = l.panes.iter().map(|p| p.id.0).collect();
        pane_ids.sort_unstable();
        match &l.tree {
            Some(t) => assert_eq!(sorted_ids(t), pane_ids),
            None => assert!(pane_ids.is_empty()),
        }
        assert_eq!(l.focused_pane.is_some(), !l.panes.is_empty());
        if let Some(f) = l.focused_pane {
            assert!(l.pane(f).is_some());
        }
        if let Some(m) = l.maximized_pane {
            assert!(l.pane(m).is_some());
        }
    }

    // ---- LayoutNode ----

    #[test]
    fn rects_divide_with_a_gap_and_clamped_ratio() {
        let tree = LayoutNode::Split {
            axis: SplitAxis::Horizontal,
            ratio: 0.5,
            first: leaf(1),
            second: leaf(2),
        };
        let r = tree.rects(area(), GAP);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].1.max.x, 497.0);
        assert_eq!(r[1].1.min.x, 503.0);
        assert_eq!(r[1].1.max.x, 1000.0);
        assert_eq!(r[0].1.height(), 800.0);

        let extreme = LayoutNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.99,
            first: leaf(1),
            second: leaf(2),
        };
        let r = extreme.rects(area(), 0.0);
        assert_eq!(r[0].1.height(), 800.0 * MAX_SPLIT_RATIO);
        let low = LayoutNode::Split {
            axis: SplitAxis::Vertical,
            ratio: -3.0,
            first: leaf(1),
            second: leaf(2),
        };
        assert_eq!(
            low.rects(area(), 0.0)[0].1.height(),
            800.0 * MIN_SPLIT_RATIO
        );
    }

    #[test]
    fn rects_survive_tiny_and_degenerate_areas() {
        let tree = *split(
            SplitAxis::Horizontal,
            f32::NAN,
            leaf(1),
            split(SplitAxis::Vertical, 0.5, leaf(2), leaf(3)),
        );
        for size in [0.0_f32, 1.0, 5.0, 6.0, 7.0] {
            let tiny = Rect::from_min_size(pos2(10.0, 10.0), egui::vec2(size, size));
            for (_, r) in tree.rects(tiny, GAP) {
                assert!(r.width() >= 0.0 && r.height() >= 0.0, "{r:?} in {size}");
                assert!(r.min.x.is_finite() && r.max.x.is_finite());
                assert!(r.min.x >= tiny.min.x && r.max.x <= tiny.max.x + 1e-4);
                assert!(r.min.y >= tiny.min.y && r.max.y <= tiny.max.y + 1e-4);
            }
            for h in tree.splitters(tiny, GAP) {
                assert!(h.rect.width() >= 0.0 && h.rect.height() >= 0.0);
            }
        }
    }

    #[test]
    fn splitters_are_the_gaps_with_their_paths() {
        let tree = *split(
            SplitAxis::Horizontal,
            0.5,
            leaf(1),
            split(SplitAxis::Vertical, 0.5, leaf(2), leaf(3)),
        );
        let handles = tree.splitters(area(), GAP);
        assert_eq!(handles.len(), 2);
        assert!(handles[0].path.is_empty());
        assert_eq!(handles[0].axis, SplitAxis::Horizontal);
        assert_eq!(handles[0].rect.min.x, 497.0);
        assert_eq!(handles[0].rect.max.x, 503.0);
        assert_eq!(handles[0].rect.height(), 800.0);
        assert_eq!(handles[0].parent_rect, area());
        assert_eq!(handles[1].path, vec![true]);
        assert_eq!(handles[1].axis, SplitAxis::Vertical);
        assert_eq!(handles[1].rect.min.x, 503.0);
        assert_eq!(handles[1].rect.height(), GAP);
        assert_eq!(handles[1].parent_rect.min.x, 503.0);
        assert!(LayoutNode::Leaf(PaneId(1))
            .splitters(area(), GAP)
            .is_empty());
    }

    #[test]
    fn set_ratio_at_follows_the_path_and_clamps() {
        let mut tree = *split(
            SplitAxis::Horizontal,
            0.5,
            leaf(1),
            split(SplitAxis::Vertical, 0.5, leaf(2), leaf(3)),
        );
        assert!(tree.set_ratio_at(&[true], 0.3));
        assert!(tree.set_ratio_at(&[], 2.0));
        assert!(!tree.set_ratio_at(&[false], 0.3), "a leaf has no ratio");
        assert!(!tree.set_ratio_at(&[true, true, true], 0.3));
        assert!(!tree.set_ratio_at(&[], f32::NAN));
        let expected = *split(
            SplitAxis::Horizontal,
            MAX_SPLIT_RATIO,
            leaf(1),
            split(SplitAxis::Vertical, 0.3, leaf(2), leaf(3)),
        );
        assert_eq!(tree, expected);
    }

    #[test]
    fn split_pane_places_the_new_pane_by_direction() {
        let cases = [
            (SplitDir::Right, SplitAxis::Horizontal, 1, 2),
            (SplitDir::Left, SplitAxis::Horizontal, 2, 1),
            (SplitDir::Down, SplitAxis::Vertical, 1, 2),
            (SplitDir::Up, SplitAxis::Vertical, 2, 1),
        ];
        for (dir, axis, first, second) in cases {
            let mut tree = LayoutNode::Leaf(PaneId(1));
            assert!(tree.split_pane(PaneId(1), PaneId(2), dir, 0.4));
            assert_eq!(
                tree,
                *split(axis, 0.4, leaf(first), leaf(second)),
                "{dir:?}"
            );
        }
    }

    #[test]
    fn split_pane_recurses_and_rejects_bad_targets() {
        let mut tree = *split(SplitAxis::Horizontal, 0.5, leaf(1), leaf(2));
        assert!(tree.split_pane(PaneId(2), PaneId(3), SplitDir::Down, 0.5));
        assert_eq!(tree.pane_ids(), vec![PaneId(1), PaneId(2), PaneId(3)]);
        assert!(!tree.split_pane(PaneId(9), PaneId(4), SplitDir::Down, 0.5));
        assert!(!tree.split_pane(PaneId(1), PaneId(3), SplitDir::Down, 0.5));
        assert_eq!(tree.pane_ids().len(), 3);
    }

    #[test]
    fn remove_pane_promotes_the_sibling() {
        let tree = *split(
            SplitAxis::Horizontal,
            0.4,
            leaf(1),
            split(SplitAxis::Vertical, 0.7, leaf(2), leaf(3)),
        );
        let after = LayoutNode::remove_pane(Some(tree.clone()), PaneId(1));
        assert_eq!(
            after,
            Some(*split(SplitAxis::Vertical, 0.7, leaf(2), leaf(3)))
        );
        let after = LayoutNode::remove_pane(Some(tree.clone()), PaneId(3));
        assert_eq!(
            after,
            Some(*split(SplitAxis::Horizontal, 0.4, leaf(1), leaf(2)))
        );
        assert_eq!(
            LayoutNode::remove_pane(Some(tree.clone()), PaneId(9)),
            Some(tree)
        );
        assert_eq!(
            LayoutNode::remove_pane(Some(LayoutNode::Leaf(PaneId(1))), PaneId(1)),
            None
        );
        assert_eq!(LayoutNode::remove_pane(None, PaneId(1)), None);
    }

    #[test]
    fn contains_and_pane_ids_walk_in_order() {
        let tree = *split(
            SplitAxis::Vertical,
            0.5,
            split(SplitAxis::Horizontal, 0.5, leaf(3), leaf(1)),
            leaf(2),
        );
        assert_eq!(tree.pane_ids(), vec![PaneId(3), PaneId(1), PaneId(2)]);
        assert!(tree.contains(PaneId(1)));
        assert!(!tree.contains(PaneId(7)));
    }

    #[test]
    fn layout_with_maximize_mirrors_the_tiling_strip() {
        let tree = *split(
            SplitAxis::Horizontal,
            0.5,
            leaf(1),
            split(SplitAxis::Vertical, 0.5, leaf(2), leaf(3)),
        );
        let plain = tree.layout_with_maximize(area(), GAP, 30.0, None);
        assert_eq!(plain.len(), 3);
        assert!(plain.iter().all(|(_, _, c)| !c));
        let unknown = tree.layout_with_maximize(area(), GAP, 30.0, Some(PaneId(9)));
        assert_eq!(unknown, plain);

        let max = tree.layout_with_maximize(area(), GAP, 30.0, Some(PaneId(2)));
        assert_eq!(max.iter().map(|m| m.0).collect::<Vec<_>>(), tree.pane_ids());
        let (_, body, collapsed) = max[1];
        assert!(!collapsed);
        assert_eq!(body.min.y, 36.0);
        assert_eq!(body.max, area().max);
        let heads: Vec<_> = max.iter().filter(|m| m.2).collect();
        assert_eq!(heads.len(), 2);
        assert_eq!(heads[0].1.min.x, 0.0);
        assert_eq!(heads[0].1.height(), 30.0);
        assert_eq!(heads[0].1.width(), 497.0);
        assert_eq!(heads[1].1.min.x, 503.0);
        assert_eq!(heads[1].1.max.x, 1000.0);

        let single = LayoutNode::Leaf(PaneId(5));
        assert_eq!(
            single.layout_with_maximize(area(), GAP, 30.0, Some(PaneId(5))),
            vec![(PaneId(5), area(), false)]
        );
    }

    // ---- from_rects ----

    #[test]
    fn from_rects_handles_zero_and_one_pane() {
        assert_eq!(LayoutNode::from_rects(&[]), None);
        assert_eq!(
            LayoutNode::from_rects(&[(PaneId(4), area())]),
            Some(LayoutNode::Leaf(PaneId(4)))
        );
    }

    #[test]
    fn from_rects_keeps_a_terminal_at_the_bottom() {
        let tree = *split(
            SplitAxis::Vertical,
            0.75,
            split(SplitAxis::Horizontal, 0.5, leaf(1), leaf(2)),
            leaf(3),
        );
        let rects = tree.rects(area(), GAP);
        let inferred = LayoutNode::from_rects(&rects).unwrap();
        assert!(same_shape(&inferred, &tree, 0.01), "{inferred:?}");
        // Input order does not matter.
        let mut shuffled = rects;
        shuffled.reverse();
        let again = LayoutNode::from_rects(&shuffled).unwrap();
        assert!(same_shape(&again, &tree, 0.01), "{again:?}");
    }

    #[test]
    fn from_rects_keeps_one_left_two_right() {
        let tree = *split(
            SplitAxis::Horizontal,
            0.4,
            leaf(1),
            split(SplitAxis::Vertical, 0.3, leaf(2), leaf(3)),
        );
        let inferred = LayoutNode::from_rects(&tree.rects(area(), GAP)).unwrap();
        assert!(same_shape(&inferred, &tree, 0.01), "{inferred:?}");
    }

    #[test]
    fn from_rects_round_trips_a_grid() {
        let tree = *split(
            SplitAxis::Horizontal,
            0.5,
            split(SplitAxis::Vertical, 0.5, leaf(1), leaf(2)),
            split(SplitAxis::Vertical, 0.5, leaf(3), leaf(4)),
        );
        let rects = tree.rects(area(), GAP);
        let inferred = LayoutNode::from_rects(&rects).unwrap();
        assert_eq!(sorted_ids(&inferred), vec![1, 2, 3, 4]);
        // Whatever axis it cuts first, the tree puts every pane back where it was.
        let back = inferred.rects(area(), GAP);
        for (id, r) in rects {
            let (_, b) = back.iter().find(|(i, _)| *i == id).unwrap();
            assert!((b.min - r.min).abs().max_elem() < 1.0, "{id:?}");
            assert!((b.max - r.max).abs().max_elem() < 1.0, "{id:?}");
        }
    }

    #[test]
    fn from_rects_builds_a_valid_tree_for_overlapping_windows() {
        let rects: Vec<(PaneId, Rect)> = (0..5)
            .map(|i| {
                let off = i as f32 * 40.0;
                (
                    PaneId(i),
                    Rect::from_min_size(pos2(off, off * 0.5), egui::vec2(520.0, 640.0)),
                )
            })
            .collect();
        let tree = LayoutNode::from_rects(&rects).unwrap();
        assert_eq!(sorted_ids(&tree), vec![0, 1, 2, 3, 4]);
        for h in tree.splitters(area(), GAP) {
            assert!(h.rect.width() >= 0.0 && h.rect.height() >= 0.0);
        }
        // Identical rects (stacked windows) still produce a tree with every pane once.
        let stacked: Vec<_> = (0..3).map(|i| (PaneId(i), area())).collect();
        assert_eq!(
            sorted_ids(&LayoutNode::from_rects(&stacked).unwrap()),
            vec![0, 1, 2]
        );
    }

    #[test]
    fn from_rects_tolerates_two_pixels_of_border_overlap() {
        let a = Rect::from_min_max(pos2(0.0, 0.0), pos2(502.0, 800.0));
        let b = Rect::from_min_max(pos2(500.0, 0.0), pos2(1000.0, 800.0));
        let tree = LayoutNode::from_rects(&[(PaneId(1), a), (PaneId(2), b)]).unwrap();
        assert!(matches!(
            tree,
            LayoutNode::Split {
                axis: SplitAxis::Horizontal,
                ..
            }
        ));
    }

    // ---- WorkspaceLayout ----

    #[test]
    fn add_tab_dedups_and_focuses() {
        let mut l = WorkspaceLayout::default();
        let (a, b) = (session(), session());
        let p = l.add_tab(a);
        assert_eq!(l.add_tab(b), p);
        assert_eq!(l.pane(p).unwrap().tabs, vec![a, b]);
        assert_eq!(l.focused_kind(), Some(b));
        assert_eq!(l.add_tab(a), p);
        assert_eq!(l.pane(p).unwrap().tabs.len(), 2, "no duplicate");
        assert_eq!(l.focused_kind(), Some(a));
        assert!(l.contains_kind(b));
        assert_eq!(l.pane_of(b), Some(p));
        assert_invariants(&l);
    }

    #[test]
    fn open_in_new_window_splits_from_the_focused_pane() {
        let mut l = WorkspaceLayout::default();
        let (a, b, c) = (session(), session(), session());
        let p1 = l.open_in_new_window(a, None);
        assert_eq!(l.panes.len(), 1);
        let p2 = l.open_in_new_window(b, None);
        assert_ne!(p1, p2);
        assert_eq!(l.focused_pane, Some(p2));
        assert_eq!(
            l.tree,
            Some(*split(SplitAxis::Horizontal, 0.5, leaf(p1.0), leaf(p2.0)))
        );
        // A tall focused pane splits downward by default.
        l.pane_mut(p2).unwrap().window_rect = Some(Rect::from_min_size(
            pos2(0.0, 0.0),
            egui::vec2(300.0, 600.0),
        ));
        let p3 = l.open_in_new_window(c, None);
        assert_eq!(l.tree.as_ref().unwrap().pane_ids(), vec![p1, p2, p3]);
        assert!(matches!(
            l.tree.as_ref().unwrap(),
            LayoutNode::Split { second, .. }
                if matches!(**second, LayoutNode::Split { axis: SplitAxis::Vertical, .. })
        ));
        // An explicit direction wins.
        let d = session();
        let p4 = l.open_in_new_window(d, Some(SplitDir::Left));
        assert_eq!(l.focused_pane, Some(p4));
        assert_invariants(&l);
    }

    #[test]
    fn open_in_new_window_handles_existing_kinds() {
        let mut l = WorkspaceLayout::default();
        let (a, b) = (session(), session());
        let p = l.add_tab(a);
        // Alone in its pane: only focus.
        assert_eq!(l.open_in_new_window(a, Some(SplitDir::Right)), p);
        assert_eq!(l.panes.len(), 1);
        l.add_tab(b);
        // In a shared pane: detach into a new one.
        let np = l.open_in_new_window(b, Some(SplitDir::Down));
        assert_ne!(np, p);
        assert_eq!(l.pane(np).unwrap().tabs, vec![b]);
        assert_eq!(l.pane(p).unwrap().tabs, vec![a]);
        assert_eq!(l.focused_pane, Some(np));
        assert_invariants(&l);
    }

    #[test]
    fn open_in_new_window_clears_maximize() {
        let mut l = WorkspaceLayout::default();
        let p = l.add_tab(session());
        l.maximized_pane = Some(p);
        l.open_in_new_window(session(), None);
        assert_eq!(l.maximized_pane, None);
        assert_invariants(&l);
    }

    #[test]
    fn move_tab_to_new_window_needs_two_tabs() {
        let mut l = WorkspaceLayout::default();
        let (a, b, c) = (session(), session(), session());
        let p = l.add_tab(a);
        assert_eq!(
            l.move_tab_to_new_window(p, a, SplitDir::Right),
            None,
            "one tab"
        );
        l.add_tab(b);
        l.add_tab(c);
        assert_eq!(
            l.move_tab_to_new_window(p, session(), SplitDir::Right),
            None
        );
        l.maximized_pane = Some(p);
        let np = l.move_tab_to_new_window(p, b, SplitDir::Up).unwrap();
        assert_eq!(l.pane(p).unwrap().tabs, vec![a, c]);
        assert_eq!(
            l.pane(p).unwrap().active,
            1,
            "the active tab c stays active"
        );
        assert_eq!(l.pane(np).unwrap().tabs, vec![b]);
        assert_eq!(l.focused_pane, Some(np));
        assert_eq!(l.maximized_pane, None);
        assert_eq!(
            l.tree,
            Some(*split(SplitAxis::Vertical, 0.5, leaf(np.0), leaf(p.0)))
        );
        assert_invariants(&l);
    }

    #[test]
    fn move_tab_to_split_splits_another_pane() {
        let mut l = WorkspaceLayout::default();
        let (a, b, c) = (session(), session(), session());
        let p1 = l.add_tab(a);
        let p2 = l.open_in_new_window(b, Some(SplitDir::Right));
        // A one-tab pane dragged onto another pane's edge closes and reappears beside it.
        l.maximized_pane = Some(p1);
        let np = l.move_tab_to_split(p1, a, p2, SplitDir::Down).unwrap();
        assert!(l.pane(p1).is_none());
        assert_eq!(l.pane(np).unwrap().tabs, vec![a]);
        assert_eq!(
            l.tree,
            Some(*split(SplitAxis::Vertical, 0.5, leaf(p2.0), leaf(np.0)))
        );
        assert_eq!(l.focused_pane, Some(np));
        assert_eq!(l.maximized_pane, None);
        assert_invariants(&l);
        // Same pane needs two tabs.
        assert_eq!(l.move_tab_to_split(p2, b, p2, SplitDir::Left), None);
        l.focus_pane(p2);
        l.add_tab(c);
        let n2 = l.move_tab_to_split(p2, c, p2, SplitDir::Left).unwrap();
        assert_eq!(l.pane(n2).unwrap().tabs, vec![c]);
        // Bad ids and kinds change nothing.
        assert_eq!(l.move_tab_to_split(p2, b, PaneId(99), SplitDir::Up), None);
        assert_eq!(l.move_tab_to_split(p2, a, np, SplitDir::Up), None);
        assert_invariants(&l);
    }

    #[test]
    fn move_tab_to_pane_reorders_within_a_pane() {
        let mut l = WorkspaceLayout::default();
        let (a, b, c) = (session(), session(), session());
        let p = l.add_tab(a);
        l.add_tab(b);
        l.add_tab(c);
        assert!(l.move_tab_to_pane(p, c, p, Some(0)));
        assert_eq!(l.pane(p).unwrap().tabs, vec![c, a, b]);
        assert_eq!(l.pane(p).unwrap().active, 0);
        assert!(l.move_tab_to_pane(p, c, p, None));
        assert_eq!(l.pane(p).unwrap().tabs, vec![a, b, c]);
        assert_eq!(l.pane(p).unwrap().active, 2);
        assert!(l.move_tab_to_pane(p, a, p, Some(99)));
        assert_eq!(l.pane(p).unwrap().tabs, vec![b, c, a]);
        assert!(!l.move_tab_to_pane(p, session(), p, None));
        assert_invariants(&l);
    }

    #[test]
    fn move_tab_to_pane_across_closes_the_empty_source() {
        let mut l = WorkspaceLayout::default();
        let (a, b, c) = (session(), session(), session());
        let p1 = l.add_tab(a);
        let p2 = l.open_in_new_window(b, Some(SplitDir::Right));
        let p3 = l.open_in_new_window(c, Some(SplitDir::Down));
        l.maximized_pane = Some(p3);
        assert!(l.move_tab_to_pane(p3, c, p1, Some(0)));
        assert!(l.pane(p3).is_none());
        assert_eq!(l.maximized_pane, None);
        assert_eq!(l.pane(p1).unwrap().tabs, vec![c, a]);
        assert_eq!(l.focused_pane, Some(p1));
        assert_eq!(l.tree.as_ref().unwrap().pane_ids(), vec![p1, p2]);
        assert_invariants(&l);

        // A source that keeps tabs stays; invalid ids change nothing.
        assert!(l.move_tab_to_pane(p1, a, p2, None));
        assert_eq!(l.pane(p1).unwrap().tabs, vec![c]);
        assert_eq!(l.pane(p2).unwrap().tabs, vec![b, a]);
        assert!(!l.move_tab_to_pane(p1, c, PaneId(99), None));
        assert!(!l.move_tab_to_pane(PaneId(99), c, p2, None));
        assert_eq!(l.pane(p1).unwrap().tabs, vec![c]);
        assert_invariants(&l);
    }

    #[test]
    fn remove_kind_keeps_the_active_tab_and_closes_empty_panes() {
        let mut l = WorkspaceLayout::default();
        let (a, b, c, d) = (session(), session(), session(), session());
        let p1 = l.add_tab(a);
        l.add_tab(b);
        l.add_tab(c);
        let p2 = l.open_in_new_window(d, Some(SplitDir::Right));
        l.focus_tab_index(p1, 1);
        // Removing a tab before the active one keeps the same tab active.
        assert!(l.remove_kind(a));
        assert_eq!(l.pane(p1).unwrap().active_tab(), Some(b));
        // Removing the active last tab clamps.
        l.focus_tab_index(p1, 1);
        assert!(l.remove_kind(c));
        assert_eq!(l.pane(p1).unwrap().active, 0);
        assert!(!l.remove_kind(a), "already gone");
        // Closing the last tab of the focused pane closes it and moves focus.
        l.focus_pane(p2);
        l.maximized_pane = Some(p2);
        assert!(l.remove_kind(d));
        assert!(l.pane(p2).is_none());
        assert_eq!(l.focused_pane, Some(p1));
        assert_eq!(l.maximized_pane, None);
        assert_eq!(l.tree, Some(LayoutNode::Leaf(p1)));
        assert_invariants(&l);
        assert!(l.remove_kind(b));
        assert!(l.is_empty());
        assert_eq!(l.focused_pane, None);
        assert_eq!(l.tree, None);
        assert_invariants(&l);
    }

    #[test]
    fn removing_an_unfocused_pane_keeps_focus() {
        let mut l = WorkspaceLayout::default();
        let (a, b) = (session(), session());
        let p1 = l.add_tab(a);
        l.open_in_new_window(b, Some(SplitDir::Right));
        l.focus_pane(p1);
        assert!(l.remove_kind(b));
        assert_eq!(l.focused_pane, Some(p1));
        assert_invariants(&l);
    }

    #[test]
    fn focus_and_cycle_tabs() {
        let mut l = WorkspaceLayout::default();
        let (a, b, c) = (session(), multi(), WindowKind::Guide);
        let p = l.add_tab(a);
        l.add_tab(b);
        l.add_tab(c);
        assert_eq!(l.focused_kind(), Some(c));
        assert_eq!(l.cycle_tab(p, 1), Some(a), "wraps forward");
        assert_eq!(l.cycle_tab(p, -1), Some(c), "wraps backward");
        assert_eq!(l.cycle_tab(p, -4), Some(b));
        assert_eq!(l.cycle_tab(p, 0), Some(b));
        assert!(
            l.cycle_tab(p, isize::MIN).is_some(),
            "huge deltas do not overflow"
        );
        assert_eq!(l.cycle_tab(PaneId(99), 1), None);
        assert_eq!(l.focus_tab_index(p, 7), None);
        assert_eq!(l.focus_tab_index(p, 0), Some(a));
        assert!(!l.focus_pane(PaneId(99)));
        assert_invariants(&l);
    }

    #[test]
    fn rebuild_tree_from_rects_uses_pane_positions() {
        let mut l = WorkspaceLayout::default();
        let p1 = l.add_tab(session());
        let p2 = l.open_in_new_window(session(), Some(SplitDir::Right));
        let p3 = l.open_in_new_window(session(), Some(SplitDir::Down));
        let before = l.tree.clone();
        // A pane without a rect: keep the tree.
        l.pane_mut(p1).unwrap().window_rect =
            Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(500.0, 800.0)));
        l.rebuild_tree_from_rects();
        assert_eq!(l.tree, before);
        // Position-preserving: 1 on the left, 3 above 2 on the right.
        l.pane_mut(p2).unwrap().window_rect =
            Some(Rect::from_min_max(pos2(506.0, 406.0), pos2(1000.0, 800.0)));
        l.pane_mut(p3).unwrap().window_rect =
            Some(Rect::from_min_max(pos2(506.0, 0.0), pos2(1000.0, 400.0)));
        l.rebuild_tree_from_rects();
        let expected = *split(
            SplitAxis::Horizontal,
            0.5,
            leaf(p1.0),
            split(SplitAxis::Vertical, 0.5, leaf(p3.0), leaf(p2.0)),
        );
        assert!(
            same_shape(l.tree.as_ref().unwrap(), &expected, 0.02),
            "{:?}",
            l.tree
        );
        // Maximized: header strips would corrupt the tree, so it is kept.
        let kept = l.tree.clone();
        l.maximized_pane = Some(p1);
        l.pane_mut(p2).unwrap().window_rect =
            Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(300.0, 30.0)));
        l.rebuild_tree_from_rects();
        assert_eq!(l.tree, kept);
        assert_invariants(&l);
    }

    #[test]
    fn pane_ids_stay_unique_after_closing_panes() {
        let mut l = WorkspaceLayout::default();
        let a = session();
        let p1 = l.add_tab(a);
        l.remove_kind(a);
        let p2 = l.add_tab(session());
        assert_ne!(p1, p2);
        assert_invariants(&l);
    }
}
