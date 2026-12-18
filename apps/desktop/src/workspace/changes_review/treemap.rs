//! The squarified treemap layout of a review's files. Pure: files and an area in, rects out, the
//! same every time.
//!
//! Folders nest as frames. A frame keeps a `HEADER` strip at its top for its label and a `PAD` on
//! its other sides; a chain of folders with a single folder child collapses into one frame. A file's
//! weight is log-scaled, so a three-line change stays visible next to a 300-line one. A tile that
//! ends up tiny is still emitted: the UI decides what to draw.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use egui::{pos2, Pos2, Rect, Vec2};

use super::model::ReviewFile;

/// Height of the strip at the top of a folder frame, for its label.
pub const HEADER: f32 = 16.0;
/// Padding between a folder frame's edge and what it holds (left, right and bottom).
pub const PAD: f32 = 3.0;
/// A frame smaller than its header and padding plus this much room holds its children edge to edge.
const MIN_INNER: f64 = 4.0;

/// A folder's frame: its label sits in a header strip at the top of `rect`.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// `src` or, for a chain of single-child folders, `src/utils`.
    pub label: String,
    pub rect: Rect,
    pub depth: usize,
}

/// A file's tile.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    /// Index into `Review::files`.
    pub index: usize,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub frames: Vec<Frame>,
    pub tiles: Vec<Tile>,
    /// The size of the canvas the rects sit in, from the origin of the area they were laid in.
    pub size: Vec2,
}

impl Layout {
    /// The tile under `pos`, if any.
    pub fn hit(&self, pos: Pos2) -> Option<usize> {
        self.tiles
            .iter()
            .find(|t| t.rect.contains(pos))
            .map(|t| t.index)
    }
}

/// Lays `files` out inside `area`, by their size alone. A zero, negative or non-finite area gives
/// an empty layout.
#[cfg(test)]
fn layout(files: &[ReviewFile], area: Rect) -> Layout {
    lay(files, &vec![1.0; files.len()], area)
}

/// `layout` with each file's weight multiplied by its `boost`.
fn lay(files: &[ReviewFile], boost: &[f64], area: Rect) -> Layout {
    let mut out = Layout::default();
    let root = Region::from_rect(area);
    if files.is_empty() || !is_positive(root.w()) || !is_positive(root.h()) {
        return out;
    }
    out.size = area.size();
    let tree = Node::build(files, boost);
    place(&tree, root, 0, &mut out);
    out
}

/// The smallest a tile may be before the canvas grows: room for a file's name.
pub const MIN_TILE: Vec2 = Vec2::new(28.0, 18.0);
/// How many times larger than its pane the canvas may grow, as a last resort.
pub const MAX_GROWTH: f32 = 4.0;
/// How many times heavier than its size says a file may be made so its tile holds `MIN_TILE`.
const MAX_BOOST: f64 = 20.0;

/// The largest a tile is drawn: a review of a few files does not fill the pane with giant boxes.
/// The canvas shrinks to the top-left of the pane until its largest tile fits, unless that would
/// leave another tile thinner than `MIN_TILE`.
pub const MAX_TILE: Vec2 = Vec2::new(240.0, 150.0);

/// `fit_pane`, with its largest tile held to about `MAX_TILE`.
pub fn layout_fitting(files: &[ReviewFile], area: Rect) -> Layout {
    let full = fit_pane(files, area);
    let (w, h) = full.tiles.iter().fold((0.0_f32, 0.0_f32), |(w, h), t| {
        (w.max(t.rect.width()), h.max(t.rect.height()))
    });
    let mut scale = (MAX_TILE.x / w).min(MAX_TILE.y / h);
    if scale >= 0.98 {
        return full;
    }
    for _ in 0..5 {
        let shrunk = Rect::from_min_size(area.min, area.size() * scale);
        let plain = lay(files, &vec![1.0; files.len()], shrunk);
        if plain.tiles.iter().all(|t| need_of(t.rect) <= 1.02) {
            return plain;
        }
        scale = (scale + 1.0) / 2.0;
    }
    full
}

/// `layout` in `area`, with no tile thinner than `MIN_TILE`: the tiles that would be get more of
/// the area than their size says, and only when that cannot be enough (hundreds of files) does the
/// canvas grow, up to `MAX_GROWTH` times `area`, for the caller to scroll.
fn fit_pane(files: &[ReviewFile], area: Rect) -> Layout {
    let mut boost = vec![1.0_f64; files.len()];
    let mut out = lay(files, &boost, area);
    for _ in 0..12 {
        let mut changed = false;
        for t in &out.tiles {
            let need = need_of(t.rect);
            if need > 1.02 {
                let b = &mut boost[t.index];
                *b = (*b * f64::from(need)).min(MAX_BOOST);
                changed = true;
            }
        }
        if !changed {
            break;
        }
        out = lay(files, &boost, area);
    }
    let mut growth = 1.0_f32;
    for _ in 0..4 {
        let need = out
            .tiles
            .iter()
            .map(|t| need_of(t.rect))
            .fold(1.0_f32, f32::max);
        if need <= 1.02 || growth >= MAX_GROWTH {
            break;
        }
        growth = (growth * need).min(MAX_GROWTH);
        out = lay(
            files,
            &boost,
            Rect::from_min_size(area.min, area.size() * growth),
        );
    }
    out
}

/// How many times larger than it is `rect` must be to hold `MIN_TILE`; 1 when it does.
fn need_of(rect: Rect) -> f32 {
    (MIN_TILE.x / rect.width())
        .max(MIN_TILE.y / rect.height())
        .max(1.0)
}

/// A region in `f64`, so neighbours share exact edges: the same number is converted for both.
#[derive(Clone, Copy)]
struct Region {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

impl Region {
    fn from_rect(r: Rect) -> Self {
        let region = Region {
            x0: f64::from(r.min.x),
            y0: f64::from(r.min.y),
            x1: f64::from(r.max.x),
            y1: f64::from(r.max.y),
        };
        if [region.x0, region.y0, region.x1, region.y1]
            .iter()
            .all(|v| v.is_finite())
        {
            region
        } else {
            Region {
                x0: 0.0,
                y0: 0.0,
                x1: 0.0,
                y1: 0.0,
            }
        }
    }

    fn w(&self) -> f64 {
        self.x1 - self.x0
    }

    fn h(&self) -> f64 {
        self.y1 - self.y0
    }

    fn to_rect(self) -> Rect {
        Rect::from_min_max(
            pos2(self.x0 as f32, self.y0 as f32),
            pos2(self.x1 as f32, self.y1 as f32),
        )
    }

    /// What is left inside a folder frame once its header and padding are taken.
    fn inner(self) -> Region {
        let (pad, header) = (f64::from(PAD), f64::from(HEADER));
        if self.w() >= 2.0 * pad + MIN_INNER && self.h() >= header + pad + MIN_INNER {
            Region {
                x0: self.x0 + pad,
                y0: self.y0 + header,
                x1: self.x1 - pad,
                y1: self.y1 - pad,
            }
        } else {
            self
        }
    }
}

struct Leaf {
    name: String,
    index: usize,
    weight: f64,
}

/// A folder of the changed files; the root is the repo.
#[derive(Default)]
struct Node {
    dirs: BTreeMap<String, Node>,
    files: Vec<Leaf>,
    weight: f64,
}

/// False for zero, negative and NaN.
fn is_positive(v: f64) -> bool {
    v.partial_cmp(&0.0) == Some(Ordering::Greater)
}

fn file_weight(lines: usize) -> f64 {
    1.0 + (1.0 + lines as f64).ln()
}

impl Node {
    fn build(files: &[ReviewFile], boost: &[f64]) -> Node {
        let mut root = Node::default();
        for (index, file) in files.iter().enumerate() {
            let segs: Vec<&str> = file.path.split('/').filter(|s| !s.is_empty()).collect();
            let (name, dirs) = match segs.split_last() {
                Some((name, dirs)) => ((*name).to_string(), dirs),
                None => (String::new(), &segs[..]),
            };
            let weight = file_weight(file.lines()) * boost.get(index).copied().unwrap_or(1.0);
            let mut node = &mut root;
            node.weight += weight;
            for dir in dirs {
                node = node.dirs.entry((*dir).to_string()).or_default();
                node.weight += weight;
            }
            node.files.push(Leaf {
                name,
                index,
                weight,
            });
        }
        root.group_top_files();
        root
    }

    /// The files at the top of the repo, beside folders, go into a frame of their own: left loose
    /// they would be slivers along the big folders, without room for a name.
    fn group_top_files(&mut self) {
        let label = crate::i18n::t().windows.pr_root_folder.to_string();
        if self.files.is_empty() || self.dirs.is_empty() || self.dirs.contains_key(&label) {
            return;
        }
        let files = std::mem::take(&mut self.files);
        let weight = files.iter().map(|f| f.weight).sum();
        self.dirs.insert(
            label,
            Node {
                dirs: BTreeMap::new(),
                files,
                weight,
            },
        );
    }

    /// Follows a chain of folders that hold nothing but one folder; returns the joined label and
    /// the last folder of the chain.
    fn collapse<'a>(&'a self, name: &str) -> (String, &'a Node) {
        let mut label = name.to_string();
        let mut node = self;
        while node.files.is_empty() && node.dirs.len() == 1 {
            let Some((next_name, next)) = node.dirs.iter().next() else {
                break;
            };
            label.push('/');
            label.push_str(next_name);
            node = next;
        }
        (label, node)
    }
}

enum Item<'a> {
    Dir(&'a str, &'a Node),
    File(&'a Leaf),
}

impl Item<'_> {
    fn weight(&self) -> f64 {
        match self {
            Item::Dir(_, node) => node.weight,
            Item::File(leaf) => leaf.weight,
        }
    }

    fn sort_key(&self) -> (&str, usize) {
        match self {
            Item::Dir(name, _) => (*name, 0),
            Item::File(leaf) => (leaf.name.as_str(), leaf.index),
        }
    }
}

/// Heaviest first, ties by name, so the output never depends on the input order.
fn order(a: &Item, b: &Item) -> Ordering {
    b.weight()
        .total_cmp(&a.weight())
        .then_with(|| a.sort_key().cmp(&b.sort_key()))
}

fn place(node: &Node, region: Region, depth: usize, out: &mut Layout) {
    let mut items: Vec<Item> = node
        .dirs
        .iter()
        .map(|(name, dir)| Item::Dir(name, dir))
        .chain(node.files.iter().map(Item::File))
        .collect();
    items.sort_by(order);
    let weights: Vec<f64> = items.iter().map(Item::weight).collect();
    for (item, region) in items.iter().zip(squarify(&weights, region)) {
        match item {
            Item::File(leaf) => out.tiles.push(Tile {
                index: leaf.index,
                rect: region.to_rect(),
            }),
            Item::Dir(name, dir) => {
                let (label, last) = dir.collapse(name);
                out.frames.push(Frame {
                    label,
                    rect: region.to_rect(),
                    depth,
                });
                place(last, region.inner(), depth + 1, out);
            }
        }
    }
}

/// The worst aspect ratio of a row of areas laid along a side (Bruls, Huizing, van Wijk). The
/// areas are sorted descending, so `max` is the row's first and `min` its last.
fn worst(max: f64, min: f64, sum: f64, side: f64) -> f64 {
    let (side2, sum2) = (side * side, sum * sum);
    (side2 * max / sum2).max(sum2 / (side2 * min))
}

/// Squarified treemap of `weights` (positive, sorted descending) in `region`: one region per
/// weight, in order, filling it exactly. Never loops more than once per weight.
fn squarify(weights: &[f64], region: Region) -> Vec<Region> {
    let n = weights.len();
    let corner = Region {
        x0: region.x0,
        y0: region.y0,
        x1: region.x0,
        y1: region.y0,
    };
    let mut out = vec![corner; n];
    let total: f64 = weights.iter().sum();
    if n == 0 || !is_positive(total) || !is_positive(region.w()) || !is_positive(region.h()) {
        return out;
    }
    let scale = region.w() * region.h() / total;
    let areas: Vec<f64> = weights.iter().map(|w| w * scale).collect();
    let mut rest = region;
    let mut i = 0;
    while i < n {
        let wide = rest.w() >= rest.h();
        let side = if wide { rest.h() } else { rest.w() };
        if !is_positive(side) {
            // Rounding ate the last sliver: the remaining weights get empty regions.
            let edge = Region {
                x0: rest.x0,
                y0: rest.y0,
                x1: rest.x0,
                y1: rest.y0,
            };
            out[i..].fill(edge);
            break;
        }
        let mut j = i + 1;
        let mut sum = areas[i];
        while j < n {
            let next = sum + areas[j];
            if worst(areas[i], areas[j], next, side) <= worst(areas[i], areas[j - 1], sum, side) {
                sum = next;
                j += 1;
            } else {
                break;
            }
        }
        // The row is a column on the left of a wide rest, a strip on top of a tall one; the last
        // row takes whatever is left, so the edges stay exact.
        let (along0, along1) = if wide {
            (rest.y0, rest.y1)
        } else {
            (rest.x0, rest.x1)
        };
        let across_end = if wide {
            if j == n {
                rest.x1
            } else {
                (rest.x0 + sum / side).min(rest.x1)
            }
        } else if j == n {
            rest.y1
        } else {
            (rest.y0 + sum / side).min(rest.y1)
        };
        let mut acc = 0.0;
        let mut start = along0;
        for k in i..j {
            acc += areas[k];
            let end = if k + 1 == j {
                along1
            } else {
                (along0 + (along1 - along0) * acc / sum).min(along1)
            };
            out[k] = if wide {
                Region {
                    x0: rest.x0,
                    y0: start,
                    x1: across_end,
                    y1: end,
                }
            } else {
                Region {
                    x0: start,
                    y0: rest.y0,
                    x1: end,
                    y1: across_end,
                }
            };
            start = end;
        }
        if wide {
            rest.x0 = across_end;
        } else {
            rest.y0 = across_end;
        }
        i = j;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::model::{ChangeStatus, FileRole, Risk};
    use super::*;
    use egui::vec2;

    fn file(path: &str, lines: usize) -> ReviewFile {
        ReviewFile {
            path: path.to_string(),
            from: None,
            status: ChangeStatus::Modified,
            added: lines,
            removed: 0,
            role: FileRole::Source,
            risk: Risk::Low,
            reasons: Vec::new(),
        }
    }

    fn area(w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(10.0, 20.0), vec2(w, h))
    }

    fn files(specs: &[(&str, usize)]) -> Vec<ReviewFile> {
        specs.iter().map(|(p, l)| file(p, *l)).collect()
    }

    fn tile_of(layout: &Layout, index: usize) -> Rect {
        layout
            .tiles
            .iter()
            .find(|t| t.index == index)
            .map(|t| t.rect)
            .unwrap_or(Rect::NOTHING)
    }

    fn frame_of<'a>(layout: &'a Layout, label: &str) -> &'a Frame {
        layout
            .frames
            .iter()
            .find(|f| f.label == label)
            .unwrap_or_else(|| panic!("no frame {label}: {:?}", layout.frames))
    }

    fn area_of(r: Rect) -> f32 {
        r.width() * r.height()
    }

    /// Every invariant that must hold for a non-degenerate area.
    fn assert_invariants(files: &[ReviewFile], area: Rect, layout: &Layout) {
        // one tile per file, each exactly once
        let mut seen: Vec<usize> = layout.tiles.iter().map(|t| t.index).collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..files.len()).collect::<Vec<_>>());
        for t in &layout.tiles {
            let r = t.rect;
            assert!(
                [r.min.x, r.min.y, r.max.x, r.max.y]
                    .iter()
                    .all(|v| v.is_finite()),
                "{r:?}"
            );
            assert!(r.width() > 0.0 && r.height() > 0.0, "empty tile {r:?}");
            assert!(area.contains_rect(r), "{r:?} outside {area:?}");
        }
        for f in &layout.frames {
            assert!(area.contains_rect(f.rect), "frame {:?} outside", f.rect);
            assert!(f.rect.width() > 0.0 && f.rect.height() > 0.0);
        }
        // no overlap (a hair of tolerance for f32 edges)
        for (a, ta) in layout.tiles.iter().enumerate() {
            for tb in &layout.tiles[a + 1..] {
                let shared = ta.rect.intersect(tb.rect);
                let overlap = shared.width().max(0.0) * shared.height().max(0.0);
                assert!(overlap < 1e-3, "{:?} overlaps {:?}", ta.rect, tb.rect);
            }
        }
        // each tile sits in a frame that ends at its own folder (labels are relative to the
        // parent frame, so a chain `a/b` ends at `b`)
        for t in &layout.tiles {
            let path = &files[t.index].path;
            let mut dirs: Vec<&str> = path.split('/').collect();
            dirs.pop();
            let Some(last) = dirs.last() else {
                continue;
            };
            let inside = layout
                .frames
                .iter()
                .any(|f| f.label.rsplit('/').next() == Some(*last) && f.rect.contains_rect(t.rect));
            assert!(inside, "{path} not inside a frame of its folder");
        }
        // frames nest inside a frame one level up
        for f in &layout.frames {
            if f.depth == 0 {
                continue;
            }
            let inside = layout
                .frames
                .iter()
                .any(|p| p.depth + 1 == f.depth && p.rect.contains_rect(f.rect));
            assert!(inside, "frame {} not inside a parent frame", f.label);
        }
    }

    fn generated(count: usize, dirs: bool) -> Vec<ReviewFile> {
        (0..count)
            .map(|i| {
                let lines = (i * 37) % 400;
                if dirs {
                    file(&format!("d{}/s{}/f{i}.rs", i % 7, i % 5), lines)
                } else {
                    file(&format!("f{i}.rs"), lines)
                }
            })
            .collect()
    }

    #[test]
    fn empty_input_is_an_empty_layout() {
        let l = layout(&[], area(600.0, 400.0));
        assert!(l.frames.is_empty() && l.tiles.is_empty());
        assert_eq!(l, Layout::default());
        assert_eq!(l.hit(pos2(50.0, 50.0)), None);
    }

    #[test]
    fn one_file_fills_the_area() {
        let a = area(600.0, 400.0);
        let l = layout(&files(&[("main.rs", 10)]), a);
        assert_eq!(l.tiles.len(), 1);
        assert!(l.frames.is_empty());
        assert_eq!(l.tiles[0].rect, a);
        assert_eq!(l.tiles[0].index, 0);
    }

    #[test]
    fn root_files_fill_the_area_exactly() {
        let a = area(600.0, 400.0);
        let fs = files(&[("a.rs", 10), ("b.rs", 200), ("c.rs", 3), ("d.rs", 50)]);
        let l = layout(&fs, a);
        assert_invariants(&fs, a, &l);
        let total: f32 = l.tiles.iter().map(|t| area_of(t.rect)).sum();
        assert!((total - area_of(a)).abs() < 1.0, "{total}");
    }

    #[test]
    fn tile_area_follows_the_log_weight() {
        let a = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0));
        let fs = files(&[("big.rs", 300), ("small.rs", 3)]);
        let l = layout(&fs, a);
        let (big, small) = (area_of(tile_of(&l, 0)), area_of(tile_of(&l, 1)));
        let want = file_weight(300) / file_weight(3);
        assert!((big / small - want as f32).abs() < 1e-2, "{}", big / small);
        // log scaling keeps the small one visible: far from 300:3
        assert!(big / small < 4.0);
        assert!(small > 1000.0);
    }

    #[test]
    fn zero_line_file_still_has_a_tile() {
        let a = area(300.0, 200.0);
        let fs = files(&[("renamed.rs", 0), ("a.rs", 40)]);
        let l = layout(&fs, a);
        assert_invariants(&fs, a, &l);
        assert!(area_of(tile_of(&l, 0)) > 100.0);
    }

    #[test]
    fn folder_gets_a_frame_with_header_and_padding() {
        let a = area(600.0, 400.0);
        let fs = files(&[("src/a.rs", 50), ("src/b.rs", 20), ("README.md", 5)]);
        let l = layout(&fs, a);
        assert_invariants(&fs, a, &l);
        // `src`, and the frame of the top file beside it.
        assert_eq!(l.frames.len(), 2);
        let f = frame_of(&l, "src");
        assert_eq!(f.depth, 0);
        for i in [0, 1] {
            let t = tile_of(&l, i);
            assert!(t.min.y >= f.rect.min.y + HEADER - 1e-3);
            assert!(t.min.x >= f.rect.min.x + PAD - 1e-3);
            assert!(t.max.x <= f.rect.max.x - PAD + 1e-3);
            assert!(t.max.y <= f.rect.max.y - PAD + 1e-3);
        }
        // the root file is outside the frame
        assert!(!f.rect.contains_rect(tile_of(&l, 2)));
    }

    #[test]
    fn single_child_folder_chains_collapse() {
        let a = area(600.0, 400.0);
        let fs = files(&[("a/b/c/x.ts", 10), ("a/b/c/y.ts", 20)]);
        let l = layout(&fs, a);
        assert_invariants(&fs, a, &l);
        assert_eq!(l.frames.len(), 1);
        assert_eq!(l.frames[0].label, "a/b/c");
        assert_eq!(l.frames[0].depth, 0);
    }

    #[test]
    fn a_single_file_in_a_chain_still_gets_the_collapsed_frame() {
        let a = area(300.0, 200.0);
        let fs = files(&[("src/utils/x.ts", 10)]);
        let l = layout(&fs, a);
        assert_invariants(&fs, a, &l);
        assert_eq!(l.frames.len(), 1);
        assert_eq!(l.frames[0].label, "src/utils");
    }

    #[test]
    fn a_folder_with_a_file_and_a_folder_does_not_collapse() {
        let a = area(600.0, 400.0);
        let fs = files(&[("a/y.ts", 30), ("a/b/x.ts", 30), ("a/b/z.ts", 30)]);
        let l = layout(&fs, a);
        assert_invariants(&fs, a, &l);
        assert_eq!(frame_of(&l, "a").depth, 0);
        assert_eq!(frame_of(&l, "b").depth, 1);
        assert_eq!(l.frames.len(), 2);
    }

    #[test]
    fn a_collapsed_chain_ends_at_a_fork() {
        let a = area(600.0, 400.0);
        let fs = files(&[
            ("src/app/ui/a.ts", 30),
            ("src/app/ui/b.ts", 30),
            ("src/app/core/c.ts", 30),
        ]);
        let l = layout(&fs, a);
        assert_invariants(&fs, a, &l);
        assert_eq!(frame_of(&l, "src/app").depth, 0);
        assert_eq!(frame_of(&l, "ui").depth, 1);
        assert_eq!(frame_of(&l, "core").depth, 1);
    }

    #[test]
    fn nested_frames_are_listed_parents_first() {
        let a = area(600.0, 400.0);
        let fs = files(&[("a/x.ts", 10), ("a/b/y.ts", 10), ("a/b/z.ts", 10)]);
        let l = layout(&fs, a);
        let pa = l.frames.iter().position(|f| f.label == "a");
        let pb = l.frames.iter().position(|f| f.label == "b");
        assert!(pa < pb);
    }

    #[test]
    fn a_tiny_frame_holds_its_children_edge_to_edge() {
        // Too small for a header: no reservation, the tiles still fit.
        let a = area(20.0, 10.0);
        let fs = files(&[("d/a.rs", 5), ("d/b.rs", 5)]);
        let l = layout(&fs, a);
        assert_invariants(&fs, a, &l);
        assert_eq!(l.frames[0].rect, a);
    }

    #[test]
    fn three_hundred_files_in_a_small_area() {
        let a = area(600.0, 400.0);
        for dirs in [false, true] {
            let fs = generated(300, dirs);
            let l = layout(&fs, a);
            assert_eq!(l.tiles.len(), 300);
            assert_invariants(&fs, a, &l);
        }
    }

    #[test]
    fn thousands_of_files_do_not_degenerate() {
        let a = area(800.0, 600.0);
        let fs = generated(2000, true);
        let l = layout(&fs, a);
        assert_invariants(&fs, a, &l);
    }

    #[test]
    fn extreme_weights_keep_every_tile() {
        let a = area(600.0, 400.0);
        let mut fs = files(&[("huge.rs", 5_000_000)]);
        fs.extend((0..100).map(|i| file(&format!("tiny{i}.rs"), 0)));
        let l = layout(&fs, a);
        assert_invariants(&fs, a, &l);
    }

    #[test]
    fn tiny_area_does_not_panic_and_keeps_all_tiles() {
        for (w, h) in [
            (1.0, 1.0),
            (0.5, 0.5),
            (0.001, 400.0),
            (400.0, 0.001),
            (2.0, 2.0),
        ] {
            let a = area(w, h);
            let fs = generated(50, true);
            let l = layout(&fs, a);
            assert_eq!(l.tiles.len(), 50, "{w}x{h}");
            for t in &l.tiles {
                assert!(a.contains_rect(t.rect), "{w}x{h}");
                assert!(t.rect.width() >= 0.0 && t.rect.height() >= 0.0);
                assert!(t.rect.min.x.is_finite() && t.rect.max.y.is_finite());
            }
        }
    }

    #[test]
    fn degenerate_areas_give_an_empty_layout() {
        let fs = files(&[("a.rs", 1), ("d/b.rs", 2)]);
        let bad = [
            Rect::from_min_size(pos2(0.0, 0.0), vec2(0.0, 0.0)),
            Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 0.0)),
            Rect::from_min_size(pos2(0.0, 0.0), vec2(0.0, 100.0)),
            Rect::from_min_max(pos2(10.0, 10.0), pos2(0.0, 0.0)),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(f32::NAN, 10.0)),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(f32::INFINITY, 10.0)),
            Rect::NOTHING,
        ];
        for a in bad {
            assert_eq!(layout(&fs, a), Layout::default(), "{a:?}");
        }
    }

    #[test]
    fn layout_is_deterministic() {
        let a = area(600.0, 400.0);
        let fs = generated(120, true);
        assert_eq!(layout(&fs, a), layout(&fs, a));
    }

    #[test]
    fn input_order_does_not_change_the_rects() {
        let a = area(600.0, 400.0);
        let fs = generated(60, true);
        let mut shuffled = fs.clone();
        shuffled.reverse();
        shuffled.rotate_left(17);
        let by_path = |files: &[ReviewFile], l: &Layout| -> BTreeMap<String, [u32; 4]> {
            l.tiles
                .iter()
                .map(|t| {
                    let r = t.rect;
                    (
                        files[t.index].path.clone(),
                        [
                            r.min.x.to_bits(),
                            r.min.y.to_bits(),
                            r.max.x.to_bits(),
                            r.max.y.to_bits(),
                        ],
                    )
                })
                .collect()
        };
        let one = by_path(&fs, &layout(&fs, a));
        let two = by_path(&shuffled, &layout(&shuffled, a));
        assert_eq!(one, two);
    }

    #[test]
    fn equal_weights_tie_break_by_name() {
        let a = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 50.0));
        let l = layout(&files(&[("b.rs", 10), ("a.rs", 10)]), a);
        // `a.rs` comes first, so it takes the left column of the wide area.
        assert!(tile_of(&l, 1).min.x < tile_of(&l, 0).min.x);
    }

    #[test]
    fn heavier_files_come_first() {
        let a = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 50.0));
        let l = layout(&files(&[("a.rs", 1), ("b.rs", 500)]), a);
        assert!(tile_of(&l, 1).min.x < tile_of(&l, 0).min.x);
    }

    #[test]
    fn hit_finds_the_tile_at_its_center() {
        let a = area(600.0, 400.0);
        let fs = generated(80, true);
        let l = layout(&fs, a);
        for t in &l.tiles {
            let found = l.hit(t.rect.center());
            assert_eq!(found, Some(t.index), "{:?}", t.rect);
        }
        assert_eq!(l.hit(pos2(-5.0, -5.0)), None);
        assert_eq!(l.hit(pos2(5000.0, 5000.0)), None);
    }

    #[test]
    fn hit_misses_a_frame_header() {
        let a = area(600.0, 400.0);
        let fs = files(&[("src/a.rs", 50), ("src/b.rs", 20)]);
        let l = layout(&fs, a);
        let f = frame_of(&l, "src");
        let in_header = pos2(f.rect.center().x, f.rect.min.y + HEADER / 2.0);
        assert_eq!(l.hit(in_header), None);
    }

    #[test]
    fn repeated_paths_each_get_a_tile() {
        let a = area(200.0, 100.0);
        let fs = files(&[("a.rs", 10), ("a.rs", 10)]);
        let l = layout(&fs, a);
        assert_invariants(&fs, a, &l);
    }

    #[test]
    fn odd_paths_do_not_panic() {
        let a = area(200.0, 100.0);
        let fs = files(&[
            ("", 1),
            ("/", 1),
            ("a//b.rs", 1),
            ("/lead.rs", 1),
            ("trail/", 1),
        ]);
        let l = layout(&fs, a);
        assert_eq!(l.tiles.len(), 5);
    }

    #[test]
    fn deep_paths_do_not_overflow() {
        let a = area(600.0, 400.0);
        let deep = format!("{}/leaf.rs", vec!["d"; 200].join("/"));
        let fs = vec![file(&deep, 5), file("other.rs", 5)];
        let l = layout(&fs, a);
        assert_eq!(l.tiles.len(), 2);
        assert_eq!(l.frames.len(), 2);
        let chain = l.frames.iter().find(|f| f.label.contains('/'));
        assert_eq!(chain.map(|f| f.label.split('/').count()), Some(200));
    }

    #[test]
    fn squarify_rows_stay_squarish() {
        let a = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
        let fs = generated(40, false);
        let l = layout(&fs, a);
        let worst_ratio = l
            .tiles
            .iter()
            .map(|t| (t.rect.width() / t.rect.height()).max(t.rect.height() / t.rect.width()))
            .fold(0.0_f32, f32::max);
        assert!(worst_ratio < 6.0, "{worst_ratio}");
    }

    #[test]
    fn tiles_under_the_cap_keep_the_whole_pane() {
        let fs: Vec<ReviewFile> = (0..100).map(|i| file(&format!("f{i}.rs"), 10)).collect();
        let a = area(900.0, 700.0);
        let l = layout_fitting(&fs, a);
        assert_eq!(l.size, a.size());
        assert_eq!(l, layout(&fs, a));
    }

    #[test]
    fn a_few_files_do_not_become_giant_tiles() {
        let a = area(1200.0, 800.0);
        for n in [1, 2, 3] {
            let fs: Vec<ReviewFile> = (0..n)
                .map(|i| file(&format!("f{i}.rs"), 40 + i * 30))
                .collect();
            let l = layout_fitting(&fs, a);
            assert_eq!(l.tiles.len(), n);
            for t in &l.tiles {
                assert!(
                    t.rect.width() <= MAX_TILE.x * 1.1 && t.rect.height() <= MAX_TILE.y * 1.1,
                    "{n} files: a tile is {:?}",
                    t.rect.size()
                );
            }
            assert!(l.size.x < a.width() && l.size.y < a.height());
            assert_invariants(&fs, Rect::from_min_size(a.min, l.size), &l);
        }
    }

    #[test]
    fn the_cap_never_squeezes_a_crowded_review() {
        // One huge file among small ones: shrinking for it would leave slivers, so it is left alone.
        let mut specs: Vec<(String, usize)> = vec![("src/huge.rs".into(), 100_000)];
        specs.extend((0..40).map(|i| (format!("src/small{i}.rs"), 2)));
        let fs: Vec<ReviewFile> = specs.iter().map(|(p, l)| file(p, *l)).collect();
        let a = area(900.0, 600.0);
        let l = layout_fitting(&fs, a);
        for t in &l.tiles {
            assert!(need_of(t.rect) <= 1.05, "a sliver of {:?}", t.rect.size());
        }
    }

    #[test]
    fn a_crowded_area_gives_small_tiles_room_without_growing() {
        let mut specs: Vec<(String, usize)> =
            (0..30).map(|i| (format!("src/big{i}.rs"), 4000)).collect();
        specs.extend((0..2).map(|i| (format!("tests/small{i}.rs"), 1)));
        let fs: Vec<ReviewFile> = specs.iter().map(|(p, l)| file(p, *l)).collect();
        let a = area(500.0, 400.0);
        let thinnest = |l: &Layout| {
            l.tiles
                .iter()
                .map(|t| (t.rect.width() / MIN_TILE.x).min(t.rect.height() / MIN_TILE.y))
                .fold(f32::MAX, f32::min)
        };
        assert!(
            thinnest(&layout(&fs, a)) < 1.0,
            "the plain layout has no sliver"
        );
        let l = layout_fitting(&fs, a);
        assert_eq!(l.size, a.size(), "it fits: the canvas stays the pane");
        assert!(thinnest(&l) >= 0.95, "{}", thinnest(&l));
        assert_invariants(&fs, a, &l);
    }

    #[test]
    fn a_real_review_stays_in_its_pane() {
        // 74 files, a few huge deletions among many small changes, in a 1200x700 pane.
        let mut specs: Vec<(String, usize)> = vec![
            (
                "apps/desktop/src/workspace/blast_radius/analyze.rs".into(),
                2279,
            ),
            (
                "apps/desktop/src/workspace/blast_radius/layout.rs".into(),
                1947,
            ),
            (
                "apps/desktop/src/workspace/blast_radius/symbols.rs".into(),
                1420,
            ),
            (
                "apps/desktop/src/windows/changes_review/state.rs".into(),
                1078,
            ),
        ];
        specs.extend((0..70).map(|i| {
            (
                format!("apps/desktop/src/windows/changes_review/f{i}.rs"),
                1 + i * 3,
            )
        }));
        let fs: Vec<ReviewFile> = specs.iter().map(|(p, l)| file(p, *l)).collect();
        let a = area(1200.0, 700.0);
        let l = layout_fitting(&fs, a);
        assert!(l.size.x <= a.width() * 1.5, "grew to {:?}", l.size);
    }

    #[test]
    fn growth_is_capped() {
        let fs = generated(3000, false);
        let a = area(400.0, 300.0);
        let l = layout_fitting(&fs, a);
        assert!(l.size.x <= a.width() * MAX_GROWTH + 0.5);
        assert_eq!(l.tiles.len(), 3000);
    }

    #[test]
    fn top_files_beside_folders_share_one_frame() {
        let fs = files(&[("src/a.rs", 50), ("README.md", 3), ("Cargo.toml", 2)]);
        let a = area(600.0, 400.0);
        let l = layout(&fs, a);
        let root = &crate::i18n::t().windows.pr_root_folder;
        let frame = frame_of(&l, root);
        for i in [1, 2] {
            assert!(frame.rect.contains_rect(tile_of(&l, i)), "tile {i} outside");
        }
        assert!(!frame.rect.intersects(tile_of(&l, 0)));
        assert_invariants(&fs, a, &l);
        // Only top files: no frame at all.
        let flat = layout(&files(&[("a.rs", 5), ("b.rs", 5)]), a);
        assert!(flat.frames.is_empty());
    }
}
