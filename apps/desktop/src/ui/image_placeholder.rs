//! What a markdown picture that cannot be shown looks like: a quiet empty frame, in place of
//! egui's small red warning sign.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use egui::load::{
    ImagePoll, LoadError, SizedTexture, TextureLoadResult, TextureLoader, TexturePoll,
};
use egui::{Color32, Id, Rect, SizeHint, TextureHandle, TextureOptions, Vec2};

use crate::settings::theme;

/// Size of the frame, whatever the picture's would have been; a narrower column scales it down.
pub const SIZE: Vec2 = egui::vec2(128.0, 72.0);

/// What the drawn frame depends on: its colors and the screen's scale.
type Look = (Color32, Color32, Color32, u32);

/// A picture that failed to load.
struct Failed {
    error: String,
    look: Look,
    /// Its own, though all look the same: it tells which picture a drawn frame stands for.
    texture: TextureHandle,
    /// The pass that last drew it.
    used: u64,
}

#[derive(Default)]
struct State {
    pass: u64,
    /// By address.
    failed: HashMap<String, Failed>,
}

/// Stands in for every picture no other loader can show.
#[derive(Clone, Default)]
struct Placeholder(Arc<Mutex<State>>);

impl Placeholder {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn install(ctx: &egui::Context) {
    let placeholder = Placeholder::default();
    ctx.data_mut(|d| d.insert_temp(Id::NULL, placeholder.clone()));
    ctx.add_texture_loader(Arc::new(placeholder));
}

/// Says on hover why a picture is missing, for the ones drawn on the ui's layer since `from` (a
/// `find::next_shape` taken before).
pub fn explain_on_hover(ui: &egui::Ui, from: usize) {
    let ctx = ui.ctx();
    let Some(pointer) = ctx.pointer_hover_pos() else {
        return;
    };
    let Some(placeholder) = ctx.data(|d| d.get_temp::<Placeholder>(Id::NULL)) else {
        return;
    };
    let hovered: Vec<(egui::TextureId, Rect)> = ctx.graphics(|g| {
        let shapes = g.get(ui.layer_id()).into_iter();
        shapes
            .flat_map(|list| list.all_entries().skip(from))
            .filter(|clipped| clipped.clip_rect.contains(pointer))
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(r) if r.rect.contains(pointer) => {
                    Some((r.brush.as_ref()?.fill_texture_id, r.rect))
                }
                _ => None,
            })
            .collect()
    });
    let Some((message, rect)) = hovered.into_iter().find_map(|(texture, rect)| {
        let state = placeholder.state();
        let (uri, failed) = state
            .failed
            .iter()
            .find(|(_, f)| f.texture.id() == texture)?;
        let reason = (crate::i18n::t().chat.rich_image_failed)(&failed.error);
        Some((format!("{reason}\n{uri}"), rect))
    }) else {
        return;
    };
    // On the picture's own widget, so it goes below the tooltip with its description. Alone on its
    // line, what wraps it has the same rect and comes before it.
    let widget = ctx.viewport(|v| {
        v.this_pass
            .widgets
            .get_layer(ui.layer_id())
            .filter(|w| {
                (w.rect.min - rect.min).length() < 1.0 && (w.rect.max - rect.max).length() < 1.0
            })
            .last()
            .map(|w| w.id)
    });
    if let Some(response) = widget.and_then(|id| ctx.read_response(id)) {
        response.on_hover_text(message);
    }
}

/// A landscape in a frame, drawn in the theme's quiet colors.
fn draw(ctx: &egui::Context, (fill, border, ink, _): Look) -> Result<TextureHandle, String> {
    let [fill, border, ink] = [fill, border, ink].map(|c| {
        let [r, g, b, _] = c.to_opaque().to_array();
        format!("#{r:02x}{g:02x}{b:02x}")
    });
    let Vec2 { x: w, y: h } = SIZE;
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {w} {h}'>\
         <rect x='.5' y='.5' width='{}' height='{}' fill='{fill}' stroke='{border}'/>\
         <g transform='translate({} {})' fill='none' stroke='{ink}' stroke-width='1.5' \
         stroke-linejoin='round' stroke-linecap='round'>\
         <rect x='1' y='3' width='26' height='20' rx='2'/><circle cx='9' cy='10' r='2.2'/>\
         <path d='M1.5 20.5 9 14.5l4.5 3.5 6-6.5 7.5 7'/></g></svg>",
        w - 1.0,
        h - 1.0,
        w / 2.0 - 14.0,
        h / 2.0 - 13.0,
    );
    let scale = ctx.pixels_per_point();
    let size = SizeHint::Size {
        width: (w * scale).round() as u32,
        height: (h * scale).round() as u32,
        maintain_aspect_ratio: true,
    };
    let image = egui_extras::image::load_svg_bytes_with_size(
        svg.as_bytes(),
        size,
        &resvg::usvg::Options::default(),
    )?;
    Ok(ctx.load_texture("image_placeholder", image, TextureOptions::LINEAR))
}

impl TextureLoader for Placeholder {
    fn id(&self) -> &str {
        concat!(module_path!(), "::Placeholder")
    }

    /// Asked before egui's own loader: leaves it every picture that loads.
    fn load(
        &self,
        ctx: &egui::Context,
        uri: &str,
        _: TextureOptions,
        size_hint: SizeHint,
    ) -> TextureLoadResult {
        let error = match ctx.try_load_image(uri, size_hint) {
            Ok(ImagePoll::Ready { .. }) => return Err(LoadError::NotSupported),
            // Not left to egui's loader: the picture may fail before it asks, and show the sign.
            Ok(ImagePoll::Pending { size }) => return Ok(TexturePoll::Pending { size }),
            Err(e) => e,
        };
        let look = (
            theme::bg_panel(),
            theme::border(),
            theme::text_muted(),
            ctx.pixels_per_point().to_bits(),
        );
        let mut state = self.state();
        let used = state.pass;
        if let Some(failed) = state.failed.get_mut(uri).filter(|f| f.look == look) {
            failed.used = used;
            return Ok(ready(&failed.texture));
        }
        let error = error.to_string();
        tracing::debug!("picture not shown: {uri}: {error}");
        let texture = draw(ctx, look).map_err(LoadError::Loading)?;
        let poll = ready(&texture);
        let failed = Failed {
            error,
            look,
            texture,
            used,
        };
        state.failed.insert(uri.to_owned(), failed);
        Ok(poll)
    }

    fn forget(&self, uri: &str) {
        self.state().failed.remove(uri);
    }

    fn forget_all(&self) {
        self.state().failed.clear();
    }

    /// Drops the pictures no longer on screen.
    fn end_pass(&self, pass_index: u64) {
        let mut state = self.state();
        state.pass = pass_index;
        state.failed.retain(|_, f| pass_index <= f.used + 2);
    }

    fn byte_size(&self) -> usize {
        self.state()
            .failed
            .values()
            .map(|f| f.texture.byte_size())
            .sum()
    }
}

fn ready(texture: &TextureHandle) -> TexturePoll {
    TexturePoll::Ready {
        texture: SizedTexture::new(texture.id(), SIZE),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The size a picture is loaded at once its loading settles.
    fn loaded(ctx: &egui::Context, uri: &str) -> Vec2 {
        for _ in 0..200 {
            match ctx.try_load_texture(uri, TextureOptions::LINEAR, SizeHint::default()) {
                Ok(TexturePoll::Ready { texture }) => return texture.size,
                Ok(TexturePoll::Pending { .. }) => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(e) => panic!("{uri}: {e}"),
            }
        }
        panic!("{uri} never loaded");
    }

    #[test]
    fn only_a_picture_that_cannot_load_gets_the_placeholder() {
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        install(&ctx);
        let dir = std::env::temp_dir().join(format!("xade-placeholder-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.png");
        image::RgbaImage::new(40, 20).save(&good).unwrap();
        std::fs::write(dir.join("broken.png"), "not a picture").unwrap();

        let file = |name: &str| format!("file://{}", dir.join(name).display());
        assert_eq!(loaded(&ctx, &file("good.png")), egui::vec2(40.0, 20.0));
        assert_eq!(loaded(&ctx, &file("broken.png")), SIZE);
        assert_eq!(loaded(&ctx, &file("gone.png")), SIZE);
        assert_eq!(loaded(&ctx, "https://example.com/badge.svg"), SIZE);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A picture whose loading ends, badly, between two looks at it.
    struct FailsOnSecondLook(std::sync::atomic::AtomicUsize);

    impl egui::load::ImageLoader for FailsOnSecondLook {
        fn id(&self) -> &str {
            "fails_on_second_look"
        }
        fn load(&self, _: &egui::Context, _: &str, _: SizeHint) -> egui::load::ImageLoadResult {
            match self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
                0 => Ok(ImagePoll::Pending { size: None }),
                _ => Err(LoadError::Loading("broken".into())),
            }
        }
        fn forget(&self, _: &str) {}
        fn forget_all(&self) {}
        fn byte_size(&self) -> usize {
            0
        }
    }

    #[test]
    fn a_picture_failing_while_it_is_asked_for_never_shows_the_warning_sign() {
        let ctx = egui::Context::default();
        install(&ctx);
        ctx.add_image_loader(Arc::new(FailsOnSecondLook(Default::default())));
        assert_eq!(loaded(&ctx, "late.png"), SIZE);
    }

    #[test]
    fn hovering_a_missing_picture_says_which_and_why() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut cache = crate::chat::rich::markdown::new_cache();
        let mut frame = |events: Vec<egui::Event>, time: f64| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700.0, 500.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                // Alone in its block, as a badge is: what wraps it has the very same rect.
                for (i, name) in ["One", "Two"].iter().enumerate() {
                    let file = name.to_lowercase();
                    let text = format!("[![{name}](https://x.y/{file}.png)](https://x.y)");
                    crate::chat::rich::markdown::markdown(ui, &mut cache, i, &text);
                }
            });
            out.textures_delta.clear();
            let (mut pictures, mut texts) = (Vec::new(), String::new());
            for clipped in &out.shapes {
                match &clipped.shape {
                    egui::Shape::Rect(r) if r.rect.size() == SIZE => pictures.push(r.rect),
                    egui::Shape::Text(t) => texts.push_str(t.galley.text()),
                    _ => {}
                }
            }
            (pictures, texts)
        };
        frame(vec![], 0.0);
        let (pictures, texts) = frame(vec![], 0.1);
        assert_eq!(pictures.len(), 2);
        assert!(!texts.contains("Could not load"), "{texts}");
        for (n, (at, shown, other)) in [
            (pictures[0], "one.png", "two.png"),
            (pictures[1], "two.png", "one.png"),
        ]
        .into_iter()
        .enumerate()
        {
            let start = 10.0 * (n + 1) as f64;
            frame(vec![egui::Event::PointerMoved(at.center())], start);
            for step in 1..5 {
                frame(vec![], start + f64::from(step));
            }
            let (_, texts) = frame(vec![], start + 6.0);
            assert!(texts.contains("Could not load image: "), "{texts}");
            assert!(texts.contains(shown) && !texts.contains(other), "{texts}");
            assert!(texts.contains(["One", "Two"][n]), "{texts}");
        }
    }
}
