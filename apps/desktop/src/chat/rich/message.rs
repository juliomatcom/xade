//! Draws assistant text as its blocks: markdown, inline SVGs and images (with the lightbox that
//! zooms them) and canvas cards. Shared by single and multi-session chats.

use std::fmt::Debug;
use std::hash::Hash;
use std::ops::Range;
use std::path::{Path, PathBuf};

use egui::{RichText, Stroke, Vec2};
use egui_commonmark::CommonMarkCache;
use uuid::Uuid;

use super::blocks::{format_bytes, parse_streaming, streaming_card, RichBlock, RichBlocksCache};
use super::markdown::markdown;
use super::path_links::PathLinks;
use crate::chat::canvas::{Canvases, Status, OPENED_FOR};
use crate::chat::media::{self, MediaCache, MediaKey, MediaState, Zoom};
use crate::settings::theme;
use crate::ui::controls;
use crate::workspace::find;

/// The placeholder a loading picture holds its place with.
const SKELETON: Vec2 = egui::vec2(240.0, 120.0);
/// Margin around an SVG on its background.
const VECTOR_MARGIN: i8 = 8;
/// Share of the window the lightbox takes.
const LIGHTBOX_SHARE: f32 = 0.9;
const LIGHTBOX_MIN_WIDTH: f32 = 320.0;
/// Height of the lightbox's title row.
const LIGHTBOX_HEADER: f32 = 36.0;
/// Longer than any fence a shown source is likely to hold.
const SOURCE_FENCE: &str = "~~~~~~~~";

/// What drawing a message needs from its window.
pub struct RichView<'a> {
    pub md_cache: &'a mut CommonMarkCache,
    pub links: &'a mut PathLinks,
    pub blocks: &'a mut RichBlocksCache,
    pub media: &'a MediaCache,
    pub cwd: &'a Path,
    /// While a search marks the chat: collects the shape places of pictures and cards, whose
    /// text it neither counts nor marks.
    pub unsearched: Option<&'a mut Vec<Range<usize>>>,
}

impl RichView<'_> {
    /// A finished message (`id` names its text); returns a clicked file path.
    pub fn message(&mut self, ui: &mut egui::Ui, id: Uuid, text: &str) -> Option<PathBuf> {
        let mut clicked = None;
        for (i, block) in self.blocks.blocks(id, text).iter().enumerate() {
            match block.view(text) {
                RichBlock::Markdown(md) => {
                    let link = self
                        .links
                        .markdown_block(ui, self.md_cache, self.cwd, id, i, md);
                    clicked = clicked.or(link);
                }
                rich => {
                    let id = egui::Id::unique(("rich_block", id, i));
                    let from = self.unsearched.is_some().then(|| find::next_shape(ui));
                    draw(ui, self.md_cache, self.media, self.cwd, id, rich);
                    if let (Some(skip), Some(from)) = (self.unsearched.as_deref_mut(), from) {
                        skip.push(from..find::next_shape(ui));
                    }
                }
            }
        }
        clicked
    }

    /// The text streamed so far; `salt` names the stream.
    pub fn live(&mut self, ui: &mut egui::Ui, salt: impl Hash + Debug + Copy, text: &str) {
        for (i, block) in parse_streaming(text).into_iter().enumerate() {
            let id = egui::Id::unique(("rich_live", salt, i));
            draw(ui, self.md_cache, self.media, self.cwd, id, block);
        }
    }
}

fn draw(
    ui: &mut egui::Ui,
    cache: &mut CommonMarkCache,
    media: &MediaCache,
    cwd: &Path,
    id: egui::Id,
    block: RichBlock<'_>,
) {
    match block {
        RichBlock::Markdown(text) => markdown(ui, cache, id, text),
        RichBlock::Svg { source, hash } => {
            let picture = Picture {
                key: MediaKey::Svg(hash),
                title: "SVG",
                source: Some(source),
            };
            picture.show(ui, cache, media, id);
        }
        RichBlock::Image { alt, dest } => {
            let picture = Picture {
                key: MediaKey::image(dest, cwd),
                title: if alt.is_empty() { dest } else { alt },
                source: None,
            };
            picture.show(ui, cache, media, id);
        }
        RichBlock::Math { tex, hash } => {
            draw_math(ui, media, id, tex, hash);
        }
        RichBlock::Canvas {
            title,
            source,
            hash,
        } => {
            let card = Canvas {
                title,
                source,
                hash,
            };
            card.show(ui, cache, &media.canvases, id);
        }
        RichBlock::Streaming { kind, title, bytes } => streaming_card(ui, kind, title, bytes),
    }
}

fn code(ui: &mut egui::Ui, cache: &mut CommonMarkCache, id: egui::Id, lang: &str, source: &str) {
    let fenced = format!("{SOURCE_FENCE}{lang}\n{source}\n{SOURCE_FENCE}");
    markdown(ui, cache, id, &fenced);
}

fn draw_math(ui: &mut egui::Ui, media: &MediaCache, id: egui::Id, tex: &str, hash: u64) {
    let [r, g, b, _] = theme::text().to_srgba_unmultiplied();
    let key = MediaKey::Math {
        hash,
        color: [r, g, b],
    };
    // As wide as the chat at most.
    let fitted = |ui: &egui::Ui, size: Vec2| {
        let max_w = ui.available_width().max(40.0);
        if size.x > max_w && size.x > 0.0 {
            size * (max_w / size.x)
        } else {
            size
        }
    };
    let rect = ui
        .push_id(id, |ui| {
            ui.add_space(4.0);
            ui.vertical_centered(|ui| match media.state(&key, false) {
                Some(MediaState::Ready { texture, size, .. }) => {
                    let shown = fitted(ui, size);
                    ui.add(egui::Image::from_texture((texture.id(), shown)))
                        .on_hover_text(tex);
                }
                // Seen before: its room, so the chat does not jump when it lands again.
                None | Some(MediaState::Loading) => match media.known_size(&key) {
                    Some((size, _)) => {
                        let shown = fitted(ui, size);
                        ui.allocate_space(shown);
                    }
                    None => {
                        ui.label(RichText::new(tex).monospace().color(theme::text_muted()));
                    }
                },
                Some(MediaState::Failed(_)) => {
                    ui.label(RichText::new(tex).monospace());
                }
            });
            ui.add_space(4.0);
        })
        .response
        .rect;
    // Only what is on screen is rendered, and stays cached.
    if ui.is_rect_visible(rect) {
        media.show(ui.ctx(), &key, false, Some(tex));
    }
}

fn secondary_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).color(theme::text()))
        .fill(theme::broadcast_bg())
        .stroke(Stroke::new(1.0, theme::broadcast_border()))
}

fn secondary_small_button(label: &str) -> egui::Button<'_> {
    secondary_button(label).small()
}

/// A `canvas` block: its card, which opens it in the browser.
struct Canvas<'a> {
    title: &'a str,
    source: &'a str,
    hash: u64,
}

impl Canvas<'_> {
    fn show(
        self,
        ui: &mut egui::Ui,
        cache: &mut CommonMarkCache,
        canvases: &Canvases,
        id: egui::Id,
    ) {
        let t = &crate::i18n::t().chat;
        let open_id = id.with("source");
        let was_open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
        let mut open = was_open;
        egui::Frame::new()
            .fill(theme::bg_raised())
            .stroke(Stroke::new(1.0, theme::broadcast_border()))
            .corner_radius(controls::BADGE_RADIUS)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.push_id(id, |ui| {
                    egui::Sides::new().shrink_left().truncate().show(
                        ui,
                        |ui| {
                            controls::badge(ui, t.rich_canvas_badge, theme::accent());
                            ui.label(RichText::new(self.title).strong());
                            let size = format_bytes(self.source.len());
                            ui.colored_label(theme::text_muted(), size);
                        },
                        // Laid out from the right.
                        |ui| {
                            let label = if open {
                                t.rich_hide_source
                            } else {
                                t.rich_show_source
                            };
                            if ui.add(secondary_button(label)).clicked() {
                                open = !open;
                            }
                            self.open_button(ui, canvases);
                        },
                    );
                });
            });
        if open != was_open {
            ui.data_mut(|d| d.insert_temp(open_id, open));
        }
        if open {
            code(ui, cache, id.with("code"), "html", self.source);
        }
    }

    fn open_button(&self, ui: &mut egui::Ui, canvases: &Canvases) {
        let t = &crate::i18n::t().chat;
        let label = match canvases.status(self.hash) {
            None => {
                if ui.add(secondary_button(t.rich_open)).clicked() {
                    canvases.open(self.title, self.source, self.hash);
                }
                return;
            }
            Some(Status::Opening) => t.rich_opening,
            Some(Status::Opened(at)) => {
                // Back to "Open" on time even when nothing else repaints.
                ui.ctx()
                    .request_repaint_after(OPENED_FOR.saturating_sub(at.elapsed()));
                t.rich_opened
            }
        };
        ui.add_enabled(false, secondary_button(label));
    }
}

/// One inline SVG or image.
struct Picture<'a> {
    key: MediaKey,
    title: &'a str,
    /// Of an `svg` block.
    source: Option<&'a str>,
}

impl Picture<'_> {
    fn show(
        self,
        ui: &mut egui::Ui,
        cache: &mut CommonMarkCache,
        media: &MediaCache,
        id: egui::Id,
    ) {
        let t = &crate::i18n::t().chat;
        let open_id = id.with("source");
        let was_open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
        let mut open = was_open;
        let state = media.state(&self.key, false);
        let rect = ui
            .push_id(id, |ui| match &state {
                None | Some(MediaState::Loading) => {
                    skeleton(ui, self.source.is_some(), media.known_size(&self.key))
                }
                Some(MediaState::Ready {
                    texture,
                    size,
                    vector,
                }) => {
                    let room = egui::vec2(
                        ui.available_width().min(media::MAX_INLINE_W),
                        media::MAX_INLINE_H,
                    );
                    // Never larger than 1:1.
                    let fitted = fit(*size, room - padding(*vector)).min(*size);
                    let framed = framed(ui, *vector, |ui| {
                        let image = egui::Image::new((texture.id(), fitted))
                            .fit_to_exact_size(fitted)
                            .alt_text(self.title)
                            .sense(egui::Sense::click());
                        ui.add(image)
                            .on_hover_cursor(egui::CursorIcon::ZoomIn)
                            .clicked()
                    });
                    ui.horizontal(|ui| {
                        let zoom = ui.add(secondary_small_button(t.rich_zoom)).clicked();
                        if zoom || framed.inner {
                            media.zoom(Zoom {
                                key: self.key.clone(),
                                title: self.title.to_string(),
                                source: self.source.map(Into::into),
                            });
                        }
                        self.actions(ui, &mut open);
                    });
                    framed.response.rect
                }
                Some(MediaState::Failed(reason)) => {
                    egui::Frame::new()
                        .fill(theme::bg_raised())
                        .stroke(Stroke::new(1.0, theme::border()))
                        .inner_margin(8)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(theme::danger(), (t.rich_image_failed)(reason));
                                if ui.add(secondary_small_button(t.rich_retry)).clicked() {
                                    media.retry(&self.key);
                                }
                                self.actions(ui, &mut open);
                            });
                        })
                        .response
                        .rect
                }
            })
            .inner;
        if open != was_open {
            ui.data_mut(|d| d.insert_temp(open_id, open));
        }
        // Only what is on screen is loaded, and stays cached.
        if ui.is_rect_visible(rect) {
            media.show(ui.ctx(), &self.key, false, self.source);
        }
        if let (true, Some(source)) = (open, self.source) {
            code(ui, cache, id.with("code"), "xml", source);
        }
    }

    /// "Show source" for an SVG block, "Open URL" for a web image.
    fn actions(&self, ui: &mut egui::Ui, open: &mut bool) {
        let t = &crate::i18n::t().chat;
        if self.source.is_some() {
            let label = if *open {
                t.rich_hide_source
            } else {
                t.rich_show_source
            };
            if ui.add(secondary_small_button(label)).clicked() {
                *open = !*open;
            }
        }
        if let MediaKey::Url(url) = &self.key {
            if media::is_web_url(url) && ui.add(secondary_small_button(t.rich_open_url)).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        }
    }
}

/// The placeholder of a picture while it loads: as large as it will be when it was seen before
/// (`known`: its 1:1 size and whether vector), so the chat does not jump when it lands.
fn skeleton(ui: &mut egui::Ui, svg: bool, known: Option<(Vec2, bool)>) -> egui::Rect {
    let t = &crate::i18n::t().chat;
    let label = if svg {
        t.rich_rendering_svg
    } else {
        t.rich_loading_image
    };
    let size = known.map_or(SKELETON, |(size, vector)| {
        let room = egui::vec2(
            ui.available_width().min(media::MAX_INLINE_W),
            media::MAX_INLINE_H,
        );
        // As `Picture::show` lays it out, with the row of buttons below it.
        let fitted = fit(size, room - padding(vector)).min(size) + padding(vector);
        fitted
            + egui::vec2(
                0.0,
                ui.spacing().item_spacing.y + ui.spacing().interact_size.y,
            )
    });
    egui::Frame::new()
        .fill(theme::bg_raised())
        .stroke(Stroke::new(1.0, theme::border()))
        .show(ui, |ui| {
            let layout = egui::Layout::top_down(egui::Align::Center);
            ui.allocate_ui_with_layout(size, layout, |ui| {
                ui.set_min_size(size);
                ui.add_space((size.y / 2.0 - 18.0).max(0.0));
                crate::ui::spinner(ui, 12.0);
                ui.label(RichText::new(label).color(theme::text_muted()));
            });
        })
        .response
        .rect
}

/// What `framed` adds around a picture, in both directions.
fn padding(vector: bool) -> Vec2 {
    if vector {
        Vec2::splat(2.0 * (f32::from(VECTOR_MARGIN) + 1.0))
    } else {
        Vec2::ZERO
    }
}

/// `size` scaled to the largest that fits `room`.
fn fit(size: Vec2, room: Vec2) -> Vec2 {
    let size = size.max(Vec2::splat(1.0));
    let room = room.max(Vec2::splat(1.0));
    size * (room.x / size.x).min(room.y / size.y)
}

/// SVGs sit on a light card, so dark strokes stay readable.
fn framed<R>(
    ui: &mut egui::Ui,
    vector: bool,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let frame = if vector {
        egui::Frame::new()
            .fill(theme::media_bg())
            .stroke(Stroke::new(1.0, theme::border()))
            .inner_margin(VECTOR_MARGIN)
    } else {
        egui::Frame::new()
    };
    frame.show(ui, body)
}

/// The zoomed picture over the whole window; Esc, Close or a click outside ends it.
pub fn lightbox(ctx: &egui::Context, media: &MediaCache) {
    let t = &crate::i18n::t().chat;
    let Some(zoom) = media.zoomed() else {
        return;
    };
    let source = zoom.source.as_deref();
    media.show(ctx, &zoom.key, false, source);
    let mut shown = media.state(&zoom.key, false);
    // An SVG is drawn again at the window's size; the inline one stands in meanwhile.
    if matches!(shown, Some(MediaState::Ready { vector: true, .. })) {
        media.show(ctx, &zoom.key, true, source);
        if let Some(large @ MediaState::Ready { .. }) = media.state(&zoom.key, true) {
            shown = Some(large);
        }
    }
    let margins = Vec2::splat(2.0 * f32::from(crate::ui::MODAL_MARGIN));
    let room = ctx.content_rect().size() * LIGHTBOX_SHARE - margins;
    let room = room - egui::vec2(0.0, LIGHTBOX_HEADER);
    let mut close = false;
    let modal = crate::ui::modal(ctx, egui::Id::unique("media_lightbox")).show(ctx, |ui| {
        let (fitted, around) = match &shown {
            Some(MediaState::Ready { size, vector, .. }) => {
                let around = padding(*vector);
                (fit(*size, room - around), around)
            }
            _ => (SKELETON, Vec2::ZERO),
        };
        ui.set_width((fitted.x + around.x).max(LIGHTBOX_MIN_WIDTH).min(room.x));
        egui::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                ui.label(RichText::new(&zoom.title).strong());
            },
            |ui| close = ui.button(t.rich_close).clicked(),
        );
        ui.vertical_centered(|ui| match &shown {
            Some(MediaState::Ready {
                texture, vector, ..
            }) => {
                framed(ui, *vector, |ui| {
                    ui.add(
                        egui::Image::new((texture.id(), fitted))
                            .fit_to_exact_size(fitted)
                            .alt_text(&zoom.title),
                    );
                });
            }
            Some(MediaState::Failed(reason)) => {
                ui.colored_label(theme::danger(), (t.rich_image_failed)(reason));
            }
            None | Some(MediaState::Loading) => {
                let size = ui.spacing().interact_size.y;
                crate::ui::spinner(ui, size);
            }
        });
    });
    if close || modal.should_close() {
        media.close_zoom();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::canvas::Job;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    struct Chat {
        md_cache: CommonMarkCache,
        links: PathLinks,
        blocks: RichBlocksCache,
        media: MediaCache,
        id: Uuid,
        text: &'static str,
    }

    fn chat(text: &'static str) -> Harness<'static, Chat> {
        let state = Chat {
            md_cache: CommonMarkCache::default(),
            links: PathLinks::default(),
            blocks: RichBlocksCache::default(),
            media: MediaCache::default(),
            id: Uuid::new_v4(),
            text,
        };
        let mut harness = Harness::builder().with_size([800.0, 700.0]).build_ui_state(
            |ui, chat: &mut Chat| {
                let mut view = RichView {
                    md_cache: &mut chat.md_cache,
                    links: &mut chat.links,
                    blocks: &mut chat.blocks,
                    media: &chat.media,
                    cwd: Path::new("/no/such/dir"),
                    unsearched: None,
                };
                view.message(ui, chat.id, chat.text);
                lightbox(ui.ctx(), &chat.media);
            },
            state,
        );
        // The spinners repaint forever, so `run` would never settle.
        harness.step();
        harness
    }

    /// Runs the pending loads here, as `App` does on a worker, and draws the result.
    fn load(harness: &mut Harness<'static, Chat>) -> usize {
        let jobs = harness.state().media.take_jobs();
        let n = jobs.len();
        for loaded in jobs.into_iter().filter_map(|job| job.run()) {
            harness.state().media.on_loaded(&harness.ctx, loaded);
        }
        harness.run_steps(2);
        n
    }

    fn click(harness: &mut Harness<'static, Chat>, label: &str) {
        harness.get_by_label(label).click();
        harness.run_steps(3);
    }

    const SVG: &str = "```svg\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 4 2\">\
                       <rect width=\"4\" height=\"2\"/></svg>\n```";

    #[test]
    fn an_svg_loads_into_a_picture_with_its_source_and_a_lightbox() {
        let mut h = chat(SVG);
        assert!(h.query_by_label("Rendering SVG…").is_some());
        assert_eq!(load(&mut h), 1);
        assert!(h.query_by_label("Rendering SVG…").is_none());

        click(&mut h, "Show source");
        assert!(h.query_by_label("Hide source").is_some());
        click(&mut h, "Hide source");
        assert!(h.query_by_label("Show source").is_some());

        assert!(h.query_by_label("Close").is_none());
        click(&mut h, "Zoom");
        assert!(h.query_by_label("Close").is_some());
        assert_eq!(load(&mut h), 1, "drawn again at the window's size");
        click(&mut h, "Close");
        assert!(h.query_by_label("Close").is_none());
        assert_eq!(load(&mut h), 0);
    }

    #[test]
    fn a_missing_image_says_why_and_retries() {
        let mut h = chat("![chart](chart.png)");
        assert!(h.query_by_label("Loading image…").is_some());
        assert_eq!(load(&mut h), 1);
        assert!(h.query_by_label_contains("Could not load image").is_some());
        assert!(h.query_by_label("Show source").is_none());
        assert!(h.query_by_label("Open URL").is_none());
        click(&mut h, "Retry");
        assert!(h.query_by_label("Loading image…").is_some());
        assert_eq!(load(&mut h), 1);
    }

    #[test]
    fn a_web_image_offers_its_address_and_other_schemes_are_refused() {
        let mut h = chat("![x](ftp://example.invalid/x.png)");
        load(&mut h);
        assert!(h.query_by_label_contains("only http and https").is_some());
        assert!(h.query_by_label("Open URL").is_none());
    }

    #[test]
    fn a_canvas_card_shows_its_source_and_follows_the_open() {
        let text = "```canvas Demo\n<p>hi</p>\n```";
        let mut h = chat(text);
        for label in ["CANVAS", "Demo", "9 B", "Open"] {
            assert!(h.query_by_label(label).is_some(), "{label}");
        }
        click(&mut h, "Show source");
        click(&mut h, "Hide source");
        assert!(h.query_by_label("Show source").is_some());

        click(&mut h, "Open");
        assert!(h.query_by_label("Opening…").is_some());
        assert!(h.query_by_label("Open").is_none());
        let jobs = h.state().media.canvases.take_jobs();
        let [Job::Canvas { hash, title, .. }] = jobs.as_slice() else {
            panic!("one canvas job, got {jobs:?}");
        };
        assert_eq!(title, "Demo");
        // The browser is not started here: the result is what `App` would deliver.
        h.state().media.canvases.finished(*hash, true);
        h.run_steps(2);
        assert!(h.query_by_label("Opened in browser").is_some());
    }

    #[test]
    fn a_picture_off_screen_is_not_loaded() {
        let text = Box::leak(format!("{}![x](x.png)", "line\n\n".repeat(80)).into_boxed_str());
        let h = chat(text);
        assert!(h.state().media.take_jobs().is_empty());
    }
}
