//! Cmd+F: search the focused window, a chat, a file or a terminal, for a word. The bar counts the matches
//! and Enter (Shift+Enter backwards) steps through them; the window scrolls to the current one
//! and marks them all.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::agents::memory::Part;
use egui::epaint::text::cursor::CCursor;
use egui::epaint::text::ByteRangeExt;
use egui::{Align, Align2, Key, RichText};
use egui_commonmark::CommonMarkCache;
use uuid::Uuid;
use xade_core::{split_broadcast_segments, Message, Role, TextSegment};

use crate::app::{App, SessionVm};
use crate::chat::conversation::segment_id;
use crate::chat::rich::blocks::{RichBlock, RichBlocksCache};
use crate::chat::rich::markdown::{self, Block};
use crate::settings::theme;
use crate::workspace::WindowKind;

/// The shortest time between two searches of a terminal for the same words: output can change it
/// every frame, and a search reads its whole history.
const TERMINAL_RESCAN: Duration = Duration::from_millis(200);

/// What the matches were computed for: the query, the window, its active tab (for multi-session),
/// and a revision of its content.
type MatchKey = (
    String,
    Option<WindowKind>,
    Option<crate::windows::multi::MultiTab>,
    u64,
);

pub struct FindState {
    pub query: String,
    /// Index of the current match.
    current: usize,
    matches: Arc<Vec<usize>>,
    key: Option<MatchKey>,
    /// When the matches were last computed.
    scanned_at: Option<Instant>,
    /// Bumped whenever the view should scroll to the current match.
    seq: u64,
    focus: bool,
}

/// What a window needs to draw its matches; published each frame for the window searched.
#[derive(Clone)]
pub struct FindMark {
    pub target: WindowKind,
    /// A file: the char index of each match. A chat: the message index of each match. A
    /// terminal: the row of each match, counted from the oldest line kept.
    pub matches: Arc<Vec<usize>>,
    pub query: String,
    /// Chars in the query.
    pub len: usize,
    pub current: usize,
    pub seq: u64,
}

/// The id a markdown Preview's search state lives under in the app's markdown cache.
pub fn preview_id(editor: crate::workspace::editor::EditorId) -> egui::Id {
    egui::Id::unique(("find_preview", editor))
}

/// Searches a Preview's rendered blocks (not its markdown source, so link targets and syntax never
/// match) and returns the block index of each match in document order: the viewer counts those in
/// text blocks, tables count their cells, and fenced code blocks count their code lines.
fn preview_matches(
    cache: &mut CommonMarkCache,
    id: egui::Id,
    text: &str,
    query: &str,
) -> Vec<usize> {
    let mut found = Vec::new();
    if query.is_empty() {
        return found;
    }
    for (k, block) in markdown::preview_blocks(text).iter().enumerate() {
        let n = match block {
            Block::Text(r) => {
                let sid = id.with(k);
                query.clone_into(cache.search_query_mut(&sid));
                cache.update_search_matches(&sid, &text[r.clone()]);
                cache.search_ranges(&sid).len()
            }
            Block::Table(t) => markdown::table_matches(t, query),
            Block::Code { code, .. } => {
                let body = code.strip_suffix('\n').unwrap_or(code);
                find_chars(body, query).len()
            }
        };
        found.extend(std::iter::repeat_n(k, n));
    }
    found
}

/// Points one text segment's viewer at the current match when it holds it (`before` matches come
/// ahead of the segment), scrolling to it when `jump`, or clears its tints when the window is not
/// being searched. Returns how many matches the segment has.
pub fn sync_text(
    cache: &mut CommonMarkCache,
    id: egui::Id,
    mark: Option<&FindMark>,
    before: usize,
    jump: bool,
) -> usize {
    let search = cache.search_cache_mut(&id);
    let count = search.search_ranges().len();
    let local = mark
        .and_then(|m| m.current.checked_sub(before))
        .filter(|l| *l < count);
    match local {
        Some(l) => {
            if jump || search.active_match != Some(l) {
                search.active_match = Some(l);
                search.sync_active_search_range();
                search.scroll_to_active_search_match();
            }
        }
        None => {
            if search.active_match.is_some() {
                search.active_match = None;
                search.set_active_search_range(None);
            }
        }
    }
    if mark.is_none() && count > 0 {
        search.set_search_ranges(Vec::new());
    }
    count
}

/// The viewer tints the current match with a background alone; this draws its glyphs black, as
/// in a file or a chat. Looks at what was drawn since `from` (a `next_idx` taken before).
pub fn blacken_current(ui: &egui::Ui, from: usize) {
    for (galley, pos, clip) in text_shapes(ui, from, &[]) {
        let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        let text = galley.text();
        for section in &galley.job.sections {
            let range = section.byte_range.as_usize();
            if section.format.background != theme::find_current() || range.end > text.len() {
                continue;
            }
            let start = text[..range.start].chars().count();
            let len = text[range].chars().count();
            paint_word(&painter, &galley, pos, start, len, true, false);
        }
    }
}

/// The place the next shape on the ui's layer will take.
pub fn next_shape(ui: &egui::Ui) -> usize {
    ui.ctx()
        .graphics(|g| g.get(ui.layer_id()).map_or(0, |l| l.next_idx().0))
}

/// Every text shape drawn on the ui's layer since `from`, outside the `skip` places: galley,
/// position, clip rect.
fn text_shapes(
    ui: &egui::Ui,
    from: usize,
    skip: &[Range<usize>],
) -> Vec<(Arc<egui::Galley>, egui::Pos2, egui::Rect)> {
    ui.ctx().graphics(|g| {
        g.get(ui.layer_id()).map_or_else(Vec::new, |list| {
            list.all_entries()
                .enumerate()
                .skip(from)
                .filter(|(i, _)| !skip.iter().any(|r| r.contains(i)))
                .map(|(_, c)| c)
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.clone(), t.pos, c.clip_rect)),
                    _ => None,
                })
                .collect()
        })
    })
}

fn mark_id() -> egui::Id {
    egui::Id::unique("find_mark")
}

/// Publishes `mark` as the bar does, for views' tests.
#[cfg(test)]
pub(crate) fn publish(ctx: &egui::Context, mark: FindMark) {
    ctx.data_mut(|d| d.insert_temp(mark_id(), mark));
}

/// The matches to draw in `window`, if it is the one being searched.
pub fn mark(ctx: &egui::Context, window: WindowKind) -> Option<FindMark> {
    ctx.data(|d| d.get_temp::<FindMark>(mark_id()))
        .filter(|m| m.target == window)
}

/// Whether the view should scroll to the current match now, and remembers that it did.
pub fn take_jump(ui: &egui::Ui, mark: &FindMark) -> bool {
    let id = egui::Id::unique(("find_seen", mark.target));
    let jump = ui.data(|d| d.get_temp::<u64>(id)) != Some(mark.seq);
    if jump {
        ui.data_mut(|d| d.insert_temp(id, mark.seq));
    }
    jump
}

impl FindState {
    pub fn new() -> Self {
        FindState {
            query: String::new(),
            current: 0,
            matches: Arc::new(Vec::new()),
            key: None,
            scanned_at: None,
            seq: 0,
            focus: true,
        }
    }

    /// Cmd+F while the bar is open: back to the text field.
    pub fn refocus(&mut self) {
        self.focus = true;
    }

    /// Recomputes matches on the next frame without resetting `current` (e.g. after clearing the
    /// shared markdown viewer cache that holds Preview search ranges).
    pub fn invalidate(&mut self) {
        if let Some((_, _, _, rev)) = &mut self.key {
            *rev = rev.wrapping_add(1);
        }
    }

    fn step(&mut self, forward: bool) {
        let n = self.matches.len();
        if n == 0 {
            return;
        }
        self.current = if forward {
            (self.current + 1) % n
        } else {
            (self.current + n - 1) % n
        };
        self.seq += 1;
    }
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Char indexes where `query` starts in `text`, ignoring case, without overlapping.
pub fn find_chars(text: &str, query: &str) -> Vec<usize> {
    let needle: Vec<char> = query.chars().map(lower).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let hay: Vec<char> = text.chars().map(lower).collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        if hay[i..i + needle.len()] == needle[..] {
            found.push(i);
            i += needle.len();
        } else {
            i += 1;
        }
    }
    found
}

/// The message index of every match in the chat's own text (yours and the assistant's), one
/// entry per match. Of an assistant message only its markdown counts: pictures and canvases are
/// drawn, so their source is not text on screen. `team`: a multi-session member's messages,
/// drawn segment by segment.
fn find_messages(
    messages: &[Message],
    query: &str,
    rich: &mut RichBlocksCache,
    team: bool,
    memory: bool,
) -> Vec<usize> {
    let mut found = Vec::new();
    if query.is_empty() {
        return found;
    }
    for (i, m) in messages.iter().enumerate() {
        let n = match m.role {
            Role::User => find_chars(&m.content_text, query).len(),
            Role::Assistant => {
                let segments = if team {
                    split_broadcast_segments(&m.content_text)
                } else {
                    Vec::new()
                };
                if segments.is_empty() {
                    reply_matches(rich, m.id, &m.content_text, query, memory)
                } else {
                    let each = segments
                        .iter()
                        .enumerate()
                        .map(|(k, segment)| match segment {
                            TextSegment::Plain(body) => {
                                reply_matches(rich, segment_id(m.id, k), body, query, memory)
                            }
                            TextSegment::Broadcast(body) => {
                                markdown_matches(rich, segment_id(m.id, k), body, query)
                            }
                        });
                    each.sum()
                }
            }
            _ => 0,
        };
        found.extend(std::iter::repeat_n(i, n));
    }
    found
}

fn markdown_matches(rich: &mut RichBlocksCache, id: Uuid, text: &str, query: &str) -> usize {
    let blocks = rich.blocks(id, text).iter();
    blocks
        .map(|block| match block.view(text) {
            RichBlock::Markdown(markdown) => find_chars(markdown, query).len(),
            _ => 0,
        })
        .sum()
}

/// Matches in an assistant's text as the chat draws it: with `memory` on, its memory tags are
/// cards, which are not searched.
fn reply_matches(
    rich: &mut RichBlocksCache,
    id: Uuid,
    text: &str,
    query: &str,
    memory: bool,
) -> usize {
    match memory
        .then(|| crate::agents::memory::parts(id, text))
        .flatten()
    {
        Some(parts) => parts
            .iter()
            .map(|part| match part {
                Part::Text(id, body) => markdown_matches(rich, *id, body, query),
                Part::Card(..) => 0,
            })
            .sum(),
        None => markdown_matches(rich, id, text, query),
    }
}

fn session_matches(vm: &mut SessionVm, query: &str, memory: bool) -> Vec<usize> {
    let team = vm.session.multi_session_id.is_some();
    find_messages(&vm.messages, query, &mut vm.rich_blocks, team, memory)
}

fn team_matches(
    vm: &mut crate::windows::multi::MultiSessionVm,
    members: &std::collections::HashMap<xade_core::SessionId, SessionVm>,
    query: &str,
    memory: bool,
) -> Vec<usize> {
    let mut found = Vec::new();
    if query.is_empty() {
        return found;
    }
    let entries = crate::windows::multi::combined_feed(vm, members);
    for (i, entry) in entries.iter().enumerate() {
        let n = match entry.kind {
            crate::windows::multi::CombinedKind::User { .. } => {
                find_chars(&entry.text, query).len()
            }
            crate::windows::multi::CombinedKind::MemberReply { .. } => {
                reply_matches(&mut vm.rich_blocks, entry.id, &entry.text, query, memory)
            }
            crate::windows::multi::CombinedKind::Broadcast { .. } => {
                markdown_matches(&mut vm.rich_blocks, entry.id, &entry.text, query)
            }
        };
        found.extend(std::iter::repeat_n(i, n));
    }
    found
}

/// Follows the focused window, recomputes the matches when the query, the window or its content
/// changed, and publishes them for the window to draw. Runs before the windows draw.
pub fn update(app: &mut App, ctx: &egui::Context) {
    let Some(f) = app.find.as_mut() else {
        ctx.data_mut(|d| d.remove::<FindMark>(mark_id()));
        return;
    };
    let target = app.focused;
    let memory = app.config.shared_memory;
    let tab = match target {
        Some(WindowKind::MultiSession(id)) => app.multi_sessions.get(&id).map(|m| m.active_tab),
        _ => None,
    };
    let revision = match target {
        Some(WindowKind::Editor(id)) => app
            .editors
            .map
            .get(&id)
            .map_or(0, |vm| vm.revision << 1 | u64::from(vm.preview)),
        Some(WindowKind::Session(id)) => app
            .sessions
            .get(&id)
            .map_or(0, |vm| vm.messages.len() as u64),
        Some(WindowKind::MultiSession(id)) => app
            .multi_sessions
            .get(&id)
            .and_then(|m| match m.active_tab {
                crate::windows::multi::MultiTab::Member(sid) => {
                    app.sessions.get(&sid).map(|vm| vm.messages.len() as u64)
                }
                crate::windows::multi::MultiTab::Team => {
                    Some(crate::windows::multi::feed_revision(m, &app.sessions))
                }
            })
            .unwrap_or(0),
        Some(WindowKind::Terminal(id)) => {
            app.terminals.get(id).map_or(0, |vm| vm.shared.revision())
        }
        Some(WindowKind::Guide) | None => 0,
    };
    let key: MatchKey = (f.query.clone(), target, tab, revision);
    // The query, the window or its tab changed, not only the content.
    let moved = f
        .key
        .as_ref()
        .is_none_or(|k| k.0 != key.0 || k.1 != key.1 || k.2 != key.2);
    let mut stale = f.key.as_ref() != Some(&key);
    if stale && !moved && matches!(target, Some(WindowKind::Terminal(_))) {
        let wait = f.scanned_at.map_or(Duration::ZERO, |at| {
            TERMINAL_RESCAN.saturating_sub(at.elapsed())
        });
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            stale = false;
        }
    }
    if stale {
        let found = match target {
            Some(WindowKind::Editor(id)) => app.editors.map.get_mut(&id).map(|vm| {
                if vm.preview {
                    preview_matches(&mut app.md_cache, preview_id(id), &vm.text, &f.query)
                } else {
                    find_chars(&vm.text, &f.query)
                }
            }),
            Some(WindowKind::Session(id)) => app
                .sessions
                .get_mut(&id)
                .map(|vm| session_matches(vm, &f.query, memory)),
            Some(WindowKind::MultiSession(id)) => match tab {
                Some(crate::windows::multi::MultiTab::Member(sid)) => app
                    .sessions
                    .get_mut(&sid)
                    .map(|vm| session_matches(vm, &f.query, memory)),
                Some(crate::windows::multi::MultiTab::Team) => app
                    .multi_sessions
                    .get_mut(&id)
                    .map(|m| team_matches(m, &app.sessions, &f.query, memory)),
                None => None,
            },
            Some(WindowKind::Terminal(id)) => {
                app.terminals.get(id).map(|vm| vm.find_rows(&f.query))
            }
            Some(WindowKind::Guide) | None => None,
        };
        f.matches = Arc::new(found.unwrap_or_default());
        if moved {
            f.current = 0;
            f.seq += 1;
        } else {
            f.current = f.current.min(f.matches.len().saturating_sub(1));
        }
        f.key = Some(key);
        f.scanned_at = Some(Instant::now());
    }
    match target {
        Some(target) if !f.query.is_empty() => {
            let mark = FindMark {
                target,
                matches: Arc::clone(&f.matches),
                query: f.query.clone(),
                len: f.query.chars().count(),
                current: f.current,
                seq: f.seq,
            };
            ctx.data_mut(|d| d.insert_temp(mark_id(), mark));
        }
        _ => ctx.data_mut(|d| d.remove::<FindMark>(mark_id())),
    }
}

/// The find bar, top right of the focused window under its header (top right of the screen when
/// no window is focused); Esc closes it.
pub fn show(app: &mut App, ctx: &egui::Context) {
    if app.find.is_none() {
        return;
    }
    let anchor = app
        .focused
        .and_then(|k| crate::workspace::geom_of(app, k))
        .and_then(|g| *g.1)
        .map(|r| r.right_top() + egui::vec2(-12.0, 42.0));
    let Some(f) = app.find.as_mut() else { return };
    let mut close = false;
    let area = egui::Area::new(egui::Id::unique("find_bar")).order(egui::Order::Foreground);
    match anchor {
        Some(p) => area.pivot(Align2::RIGHT_TOP).fixed_pos(p),
        None => area.anchor(Align2::RIGHT_TOP, egui::vec2(-16.0, 56.0)),
    }
    .show(ctx, |ui| {
        egui::Frame::popup(ui.style())
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut f.query)
                            .hint_text(crate::i18n::t().workspace.find_hint)
                            .desired_width(220.0),
                    );
                    if f.focus {
                        edit.request_focus();
                        f.focus = false;
                    }
                    let (enter, esc, shift) = ui.input(|i| {
                        (
                            i.key_pressed(Key::Enter),
                            i.key_pressed(Key::Escape),
                            i.modifiers.shift,
                        )
                    });
                    if edit.lost_focus() && enter {
                        f.step(!shift);
                        edit.request_focus();
                    } else if edit.lost_focus() && esc {
                        close = true;
                    }
                    let has_window = f.key.as_ref().is_some_and(|k| k.1.is_some());
                    let text = if !has_window {
                        crate::i18n::t().workspace.find_no_window.to_string()
                    } else if f.query.is_empty() {
                        String::new()
                    } else if f.matches.is_empty() {
                        crate::i18n::t().workspace.find_no_results.to_string()
                    } else {
                        format!("{} / {}", f.current + 1, f.matches.len())
                    };
                    ui.label(RichText::new(text).color(theme::text_muted()));
                });
            });
    });
    if close {
        app.find = None;
    }
}

/// Fills one match in `galley` (drawn at `pos`); the current one is jade with its glyphs redrawn
/// in black. Matches wrapped over two rows are skipped.
pub fn paint_word(
    painter: &egui::Painter,
    galley: &std::sync::Arc<egui::Galley>,
    pos: egui::Pos2,
    start: usize,
    len: usize,
    current: bool,
    in_chat: bool,
) {
    let a = galley.pos_from_cursor(CCursor::new(start));
    let b = galley.pos_from_cursor(CCursor::new(start + len));
    if (b.min.y - a.min.y).abs() > 1.0 {
        return;
    }
    let rect = egui::Rect::from_min_max(
        egui::pos2(pos.x + a.min.x, pos.y + a.min.y),
        egui::pos2(pos.x + b.min.x, pos.y + a.max.y),
    );
    let color = if current {
        theme::find_current()
    } else {
        theme::find_match()
    };
    painter.rect_filled(rect, 0.0, color);
    if current {
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        if in_chat {
            // Redrawing the galley as it is would paint inline code's own background back over
            // the fill, so lay its job out again without backgrounds: same fonts, same places.
            let mut job = (*galley.job).clone();
            for section in &mut job.sections {
                section.format.color = egui::Color32::BLACK;
                section.format.background = egui::Color32::TRANSPARENT;
            }
            painter.galley(pos, painter.layout_job(job), egui::Color32::BLACK);
        } else {
            painter.galley_with_override_text_color(pos, galley.clone(), egui::Color32::BLACK);
        }
    }
}

/// Marks the words of a chat message just drawn: every text shape added to the ui's layer since
/// `from` (a `next_shape` taken before drawing), but those in `skip`, which are not searched.
/// `nth` is which occurrence in the message is the current match, if any.
pub fn paint_message_words(
    ui: &egui::Ui,
    from: usize,
    skip: &[Range<usize>],
    query: &str,
    nth: usize,
) {
    let len = query.chars().count();
    let shapes = text_shapes(ui, from, skip);
    let mut seen = 0;
    for (galley, pos, clip) in shapes {
        let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        for start in find_chars(galley.text(), query) {
            paint_word(&painter, &galley, pos, start, len, seen == nth, true);
            seen += 1;
        }
    }
}

/// Marks every match in a file's text edit and scrolls to the current one when asked. Only the
/// matches on screen are drawn.
pub fn paint_text_matches(
    ui: &egui::Ui,
    galley: &std::sync::Arc<egui::Galley>,
    pos: egui::Pos2,
    mark: &FindMark,
) {
    let clip = ui.clip_rect();
    let len = mark.len;
    let rect_of = |start: usize| {
        let a = galley.pos_from_cursor(CCursor::new(start));
        let b = galley.pos_from_cursor(CCursor::new(start + len));
        egui::Rect::from_min_max(
            egui::pos2(pos.x + a.min.x, pos.y + a.min.y),
            egui::pos2(pos.x + b.min.x, pos.y + a.max.y),
        )
    };
    let top: usize = galley
        .cursor_from_pos(egui::vec2(0.0, clip.top() - pos.y))
        .index
        .into();
    let bottom: usize = galley
        .cursor_from_pos(egui::vec2(1.0e6, clip.bottom() - pos.y))
        .index
        .into();
    let m = &mark.matches;
    let (lo, hi) = (
        m.partition_point(|&s| s + len < top),
        m.partition_point(|&s| s <= bottom),
    );
    for (i, &start) in m.iter().enumerate().take(hi).skip(lo) {
        paint_word(
            ui.painter(),
            galley,
            pos,
            start,
            len,
            i == mark.current,
            false,
        );
    }
    if take_jump(ui, mark) {
        if let Some(&start) = m.get(mark.current) {
            ui.scroll_to_rect(rect_of(start), Some(Align::Center));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_occurrence_ignoring_case_without_overlap() {
        assert_eq!(find_chars("Foo bar foo FOO", "foo"), [0, 8, 12]);
        assert_eq!(find_chars("aaaa", "aa"), [0, 2]);
        assert_eq!(find_chars("a\u{e9}b", "\u{c9}"), [1]);
        assert!(find_chars("abc", "").is_empty());
        assert!(find_chars("abc", "abcd").is_empty());
    }

    #[test]
    fn the_bar_follows_the_focused_file_and_publishes_its_matches() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-find-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        // Nothing focused: the action only warns.
        app.run_action(crate::settings::keymap::Action::Find);
        assert!(app.find.is_none());
        let id = app.editors.create(None, "Foo bar foo\nfoo".into());
        let other = app.editors.create(None, "nothing here".into());
        app.focus(WindowKind::Editor(id));
        app.run_action(crate::settings::keymap::Action::Find);
        app.find.as_mut().unwrap().query = "foo".into();
        let pass = |app: &mut App| {
            ctx.run_pass(egui::RawInput::default(), |ctx| update(app, ctx))
                .drop_without_applying_deltas();
        };
        pass(&mut app);
        let mark = mark(&ctx, WindowKind::Editor(id)).expect("published");
        assert_eq!((mark.matches.as_slice(), mark.len), (&[0, 8, 12][..], 3));
        assert!(super::mark(&ctx, WindowKind::Editor(other)).is_none());
        // Enter steps to the next match and asks the view to scroll again.
        let seq = mark.seq;
        app.find.as_mut().unwrap().step(true);
        pass(&mut app);
        let next = super::mark(&ctx, WindowKind::Editor(id)).unwrap();
        assert_eq!(next.current, 1);
        assert!(next.seq > seq);
        // Focusing another window retargets the search.
        app.focus(WindowKind::Editor(other));
        pass(&mut app);
        assert!(super::mark(&ctx, WindowKind::Editor(id)).is_none());
        assert_eq!(app.find.as_ref().unwrap().matches.len(), 0);
        // Closing the bar clears the marks.
        app.find = None;
        pass(&mut app);
        assert!(super::mark(&ctx, WindowKind::Editor(other)).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_printing_terminal_is_searched_again_only_after_a_pause() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-tfind-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        let vm = crate::workspace::terminal::TerminalVm::new(None, dir.clone());
        vm.shared.feed(b"needle");
        let shared = vm.shared.clone();
        let id = app.terminals.insert(vm);
        let window = WindowKind::Terminal(id);
        app.focus(window);
        assert!(app.action_enabled(crate::settings::keymap::Action::Find));
        app.run_action(crate::settings::keymap::Action::Find);
        app.find.as_mut().unwrap().query = "needle".into();
        let found = |app: &mut App| {
            ctx.run_pass(egui::RawInput::default(), |ctx| update(app, ctx))
                .drop_without_applying_deltas();
            mark(&ctx, window).expect("published").matches.len()
        };
        assert_eq!(found(&mut app), 1);
        // A scan dated ahead of now has no age, however slowly the test runs.
        let just_scanned = |app: &mut App| {
            app.find.as_mut().unwrap().scanned_at = Some(Instant::now() + Duration::from_secs(60));
        };
        just_scanned(&mut app);
        shared.feed(b"\r\nneedle");
        assert_eq!(found(&mut app), 1, "searched again at once");
        // Other words are searched for right away.
        app.find.as_mut().unwrap().query = "need".into();
        assert_eq!(found(&mut app), 2);
        just_scanned(&mut app);
        shared.feed(b"\r\nneedle");
        assert_eq!(found(&mut app), 2);
        app.find.as_mut().unwrap().scanned_at = Instant::now().checked_sub(TERMINAL_RESCAN);
        assert_eq!(found(&mut app), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_chat_search_counts_only_the_text_on_screen() {
        let message = |role, text: &str| Message {
            id: Uuid::new_v4(),
            session_id: xade_core::SessionId::new(),
            seq: 1,
            role,
            content_text: text.into(),
            thinking_text: None,
            tool_name: None,
            tool_use_id: None,
            tool_payload_json: None,
            is_error: false,
            created_at: time::OffsetDateTime::now_utc(),
            provider_id: None,
            sender_handle: None,
        };
        let reply = "A needle.\n\n```svg\n<svg><!-- needle --></svg>\n```\n\n\
                     ```canvas needle\n<p>needle</p>\n```\n\n![needle](needle.png)\n\n\
                     ```html\n<needle>\n```";
        let messages = [
            message(Role::User, "```canvas\nneedle\n```"),
            message(Role::Assistant, reply),
            message(Role::ToolResult, "needle"),
        ];
        let mut rich = RichBlocksCache::default();
        // Yours as typed; of the reply the prose and the ordinary code block.
        for team in [false, true] {
            let found = find_messages(&messages, "needle", &mut rich, team, true);
            assert_eq!(found, [0, 1, 1], "{team}");
        }
        // A member's broadcast is drawn apart from the text around it.
        let framed = "<broadcast>\n![needle](a.png)\n</broadcast>\nneedle";
        let messages = [message(Role::Assistant, framed)];
        assert_eq!(
            find_messages(&messages, "needle", &mut rich, true, true),
            [0]
        );
        assert!(find_messages(&messages, "", &mut rich, true, true).is_empty());
        // A memory tag is a card, not searched; its source is while memory is off.
        let tagged = "needle <memory key=\"a\" scope=\"global\">needle</memory> needle";
        let messages = [message(Role::Assistant, tagged)];
        for team in [false, true] {
            let on = find_messages(&messages, "needle", &mut rich, team, true);
            assert_eq!(on, [0, 0], "{team}");
        }
    }

    #[test]
    fn skipped_shapes_are_not_marked() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let from = next_shape(ui);
            ui.label("one");
            let skip = next_shape(ui);
            ui.label("two");
            let skip = skip..next_shape(ui);
            ui.label("three");
            let texts: Vec<String> = text_shapes(ui, from, &[skip])
                .iter()
                .map(|(galley, ..)| galley.text().to_string())
                .collect();
            assert_eq!(texts, ["one", "three"]);
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn the_current_chat_match_is_redrawn_in_its_own_font_and_place() {
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                crate::settings::theme::chat_text(ui);
                let from = next_shape(ui);
                ui.horizontal_wrapped(|ui| {
                    ui.label("open ");
                    ui.code("a draft");
                    ui.label(" draft pr");
                });
                let drawn = text_shapes(ui, from, &[]);
                let after = next_shape(ui);
                paint_message_words(ui, from, &[], "draft", 1);
                let redrawn = text_shapes(ui, after, &[]);
                let [(black, pos, _)] = redrawn.as_slice() else {
                    panic!("one match is redrawn, not {}", redrawn.len());
                };
                let (original, at, _) = &drawn[2];
                assert_eq!(pos, at);
                assert_eq!(black.rect, original.rect);
                let fonts = |g: &egui::Galley| {
                    let each = g.job.sections.iter().map(|s| s.format.font_id.clone());
                    each.collect::<Vec<_>>()
                };
                assert_eq!(fonts(black), fonts(original));
            })
            .drop_without_applying_deltas();
        }
    }

    #[test]
    fn stepping_wraps_both_ways_and_asks_the_view_to_scroll() {
        let mut f = FindState::new();
        f.matches = Arc::new(vec![3, 9, 20]);
        let seq = f.seq;
        f.step(true);
        f.step(true);
        f.step(true);
        assert_eq!(f.current, 0);
        f.step(false);
        assert_eq!(f.current, 2);
        assert!(f.seq > seq);
        f.matches = Arc::new(Vec::new());
        let seq = f.seq;
        f.step(true);
        assert_eq!(f.seq, seq, "nothing to step to");
    }

    #[test]
    fn a_preview_searches_what_it_shows_and_clears_when_not_searched() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-find-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        // The link target holds a "500" that the preview never shows; prose, table and code do.
        let text = "# Notes\n\n[Section 500](#section-500) and 500\n\n| a | b |\n|---|---|\n| 500 | x |\n\n```rust\nlet n = 500;\n```";
        let id = app.editors.create(None, text.into());
        app.editors.map.get_mut(&id).unwrap().preview = true;
        app.focus(WindowKind::Editor(id));
        app.run_action(crate::settings::keymap::Action::Find);
        app.find.as_mut().unwrap().query = "500".into();
        let pass = |app: &mut App| {
            ctx.run_pass(egui::RawInput::default(), |ctx| update(app, ctx))
                .drop_without_applying_deltas();
        };
        pass(&mut app);
        let found = mark(&ctx, WindowKind::Editor(id)).expect("published");
        assert_eq!(
            *found.matches,
            vec![1, 1, 2, 3],
            "two in paragraph block 1, one in table block 2, one in code block 3"
        );

        let draw = |app: &mut App, mark: Option<&FindMark>, jump: bool| {
            let vm = app.editors.map.get_mut(&id).unwrap();
            let out = ctx.run_ui(egui::RawInput::default(), |ui| {
                crate::chat::rich::markdown::preview(
                    ui,
                    &mut app.md_cache,
                    preview_id(id),
                    &vm.text,
                    mark,
                    jump,
                );
            });
            out.drop_without_applying_deltas();
        };
        let active =
            |app: &App, block: usize| app.md_cache.active_match(&preview_id(id).with(block));
        draw(&mut app, Some(&found), true);
        assert_eq!(active(&app, 1), Some(0));
        app.find.as_mut().unwrap().step(true);
        pass(&mut app);
        let found = mark(&ctx, WindowKind::Editor(id)).unwrap();
        draw(&mut app, Some(&found), true);
        assert_eq!(active(&app, 1), Some(1));
        // The third match is the table cell: text blocks have no current match.
        app.find.as_mut().unwrap().step(true);
        pass(&mut app);
        let found = mark(&ctx, WindowKind::Editor(id)).unwrap();
        draw(&mut app, Some(&found), true);
        assert_eq!(active(&app, 1), None);
        // The fourth match is inside the code block: still renders cleanly without error.
        app.find.as_mut().unwrap().step(true);
        pass(&mut app);
        let found = mark(&ctx, WindowKind::Editor(id)).unwrap();
        draw(&mut app, Some(&found), true);
        assert_eq!(active(&app, 1), None);

        // Not being searched any more (bar closed, or another window focused) drops the tints.
        draw(&mut app, None, false);
        assert!(app
            .md_cache
            .search_ranges(&preview_id(id).with(1))
            .is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_current_match_in_a_preview_is_drawn_black_on_the_find_color() {
        let ctx = egui::Context::default();
        let mut cache = markdown::new_cache();
        let (id, text) = (
            preview_id(crate::workspace::editor::EditorId(1)),
            "foo bar foo",
        );
        assert_eq!(preview_matches(&mut cache, id, text, "foo"), vec![0, 0]);
        let mark = FindMark {
            target: WindowKind::Editor(crate::workspace::editor::EditorId(1)),
            matches: Arc::new(vec![0, 0]),
            query: "foo".into(),
            len: 3,
            current: 1,
            seq: 0,
        };
        let mut black = 0;
        for _ in 0..2 {
            let out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let from = ui
                    .ctx()
                    .graphics(|g| g.get(ui.layer_id()).map_or(0, |l| l.next_idx().0));
                markdown::preview(ui, &mut cache, id, text, Some(&mark), true);
                blacken_current(ui, from);
                black = ui.ctx().graphics(|g| {
                    g.get(ui.layer_id()).map_or(0, |l| {
                        l.all_entries()
                            .filter(|c| {
                                matches!(&c.shape, egui::Shape::Text(t)
                                if t.override_text_color == Some(egui::Color32::BLACK))
                            })
                            .count()
                    })
                });
            });
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            black, 1,
            "one match is current, and only it is redrawn black"
        );
    }

    #[test]
    fn multi_session_search_works_on_team_and_member_tabs() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-mfind-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));

        let now = time::OffsetDateTime::now_utc();
        let multi_id = xade_core::MultiSessionId::new();
        let mut member = crate::chat::composer::test_support::vm(String::new());
        member.session.multi_session_id = Some(multi_id);
        member.session.agent_handle = Some("opus-1".into());
        let sid = member.session.id;
        let mut reply = crate::app::new_message(
            &member,
            Role::Assistant,
            "needle in reply\n<broadcast>\nneedle in broadcast\n</broadcast>".into(),
            None,
        );
        reply.created_at = now + time::Duration::seconds(2);
        member.messages.push(reply);

        let multi = xade_core::MultiSession {
            id: multi_id,
            workspace_id: member.session.workspace_id,
            title: "team".into(),
            preview_snippet: String::new(),
            created_at: now,
            updated_at: now,
            team_id: None,
        };
        let team_msgs = vec![
            xade_core::TeamMessage {
                id: Uuid::new_v4(),
                multi_session_id: multi_id,
                seq: 0,
                kind: xade_core::TeamMessageKind::User { target: None },
                content_text: "needle in prompt".into(),
                created_at: now + time::Duration::seconds(1),
            },
            xade_core::TeamMessage {
                id: Uuid::new_v4(),
                multi_session_id: multi_id,
                seq: 1,
                kind: xade_core::TeamMessageKind::Broadcast {
                    sender_handle: "opus-1".into(),
                    sender_provider: xade_core::ProviderId::Claude,
                },
                content_text: "needle in broadcast".into(),
                created_at: now + time::Duration::seconds(3),
            },
        ];
        app.sessions.insert(sid, member);
        app.multi_sessions.insert(
            multi_id,
            crate::windows::multi::MultiSessionVm::new(multi, dir.clone(), vec![sid], team_msgs),
        );
        app.focus(WindowKind::MultiSession(multi_id));
        app.run_action(crate::settings::keymap::Action::Find);
        app.find.as_mut().unwrap().query = "needle".into();

        let pass = |app: &mut App| {
            ctx.run_pass(egui::RawInput::default(), |ctx| update(app, ctx))
                .drop_without_applying_deltas();
        };

        // Team tab: user prompt (0), member plain reply (1), broadcast bubble (2).
        pass(&mut app);
        let team_mark = mark(&ctx, WindowKind::MultiSession(multi_id)).expect("team mark");
        assert_eq!(*team_mark.matches, vec![0, 1, 2]);
        let seq_team = team_mark.seq;

        // Switching to the Member tab recomputes for that member and bumps `seq` to jump.
        app.multi_sessions.get_mut(&multi_id).unwrap().active_tab =
            crate::windows::multi::MultiTab::Member(sid);
        pass(&mut app);
        let member_mark = mark(&ctx, WindowKind::MultiSession(multi_id)).expect("member mark");
        assert_eq!(*member_mark.matches, vec![0, 0]);
        assert!(member_mark.seq > seq_team);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
