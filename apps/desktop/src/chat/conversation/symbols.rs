//! Provider symbols and their tints.

use super::*;

// 80x80 PNGs (4x the avatar) pre-rendered from the unmodified SVG beside each in `assets/`
// (except `anomaly-symbol.png`, fetched directly as an 80x80 PNG); the marks are their owners'
// trademarks (sources: wiki-llm/ui.md).
pub(super) const ANTHROPIC_SYMBOL: &[u8] =
    include_bytes!("../../../../../assets/anthropic-symbol.png");

pub(super) const GOOGLE_SYMBOL: &[u8] = include_bytes!("../../../../../assets/google-symbol.png");

pub(super) const CLAUDE_CODE_SYMBOL: &[u8] =
    include_bytes!("../../../../../assets/claude-code-symbol.png");

pub(super) const ANTIGRAVITY_SYMBOL: &[u8] =
    include_bytes!("../../../../../assets/antigravity-symbol.png");

pub(super) const OPENAI_SYMBOL: &[u8] = include_bytes!("../../../../../assets/openai-symbol.png");

pub(super) const ANOMALY_SYMBOL: &[u8] = include_bytes!("../../../../../assets/anomaly-symbol.png");

pub(super) const OPENCODE_SYMBOL: &[u8] =
    include_bytes!("../../../../../assets/opencode-symbol.png");

pub(super) const XAI_SYMBOL: &[u8] = include_bytes!("../../../../../assets/xai-symbol.png");

pub(super) const GROK_SYMBOL: &[u8] = include_bytes!("../../../../../assets/grok-symbol.png");

pub(super) const GITHUB_SYMBOL: &[u8] = include_bytes!("../../../../../assets/github-symbol.png");

pub(super) const COPILOT_SYMBOL: &[u8] = include_bytes!("../../../../../assets/copilot-symbol.png");

pub(super) const LOCAL_SYMBOL: &[u8] = include_bytes!("../../../../../assets/local-symbol.png");

/// Tint applied when drawing a provider's CLI symbol: white-on-transparent PNGs (OpenAI, OpenCode, Grok, GitHub Copilot)
/// tint with `theme::text()` so they stay legible on both dark and light themes.
pub(crate) fn symbol_tint(provider: ProviderId) -> egui::Color32 {
    match provider {
        ProviderId::Codex
        | ProviderId::OpenCode
        | ProviderId::Grok
        | ProviderId::Copilot
        | ProviderId::Local => theme::text(),
        ProviderId::Claude | ProviderId::Antigravity => egui::Color32::WHITE,
    }
}

/// Tint applied when drawing a provider's company symbol: Anomaly's PNG is white on opaque black,
/// so only the white-on-transparent marks (OpenAI, xAI, GitHub) are tinted, and on the light theme Anthropic's
/// off-white one.
pub(crate) fn company_symbol_tint(provider: ProviderId) -> egui::Color32 {
    match provider {
        ProviderId::Codex | ProviderId::Grok | ProviderId::Copilot | ProviderId::Local => {
            theme::text()
        }
        ProviderId::Claude if theme::mode() == theme::Mode::Light => theme::text(),
        ProviderId::Claude | ProviderId::Antigravity | ProviderId::OpenCode => egui::Color32::WHITE,
    }
}

fn company_source(provider: ProviderId) -> (&'static str, &'static str, &'static [u8]) {
    match provider {
        ProviderId::Claude => (
            "anthropic_symbol",
            "anthropic_symbol_mono",
            ANTHROPIC_SYMBOL,
        ),
        ProviderId::Antigravity => ("google_symbol", "google_symbol_mono", GOOGLE_SYMBOL),
        ProviderId::Codex => ("openai_symbol", "openai_symbol_mono", OPENAI_SYMBOL),
        ProviderId::OpenCode => ("anomaly_symbol", "anomaly_symbol_mono", ANOMALY_SYMBOL),
        ProviderId::Grok => ("xai_symbol", "xai_symbol_mono", XAI_SYMBOL),
        ProviderId::Copilot => ("github_symbol", "github_symbol_mono", GITHUB_SYMBOL),
        // Local has no company behind it: its own mark serves both.
        ProviderId::Local => ("local_symbol", "local_symbol_mono", LOCAL_SYMBOL),
    }
}

/// The logo of the company behind a provider, for window headers and the top bar.
pub(crate) fn company_symbol(
    ctx: &egui::Context,
    provider: ProviderId,
) -> Option<egui::TextureHandle> {
    let (name, _, png) = company_source(provider);
    symbol(ctx, name, png)
}

/// A provider's company symbol as a white alpha mask, for tinting single-tone.
pub(crate) fn company_symbol_mono(
    ctx: &egui::Context,
    provider: ProviderId,
) -> Option<egui::TextureHandle> {
    let (_, name, png) = company_source(provider);
    mono_symbol(ctx, name, png)
}

/// GitHub's mark, white on transparent, for the link to the repository.
pub(crate) fn github_mark(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    symbol(ctx, "github_symbol", GITHUB_SYMBOL)
}

/// The logo of a provider's CLI, the avatar of its messages.
pub(crate) fn cli_symbol(ctx: &egui::Context, provider: ProviderId) -> Option<egui::TextureHandle> {
    let (name, png) = match provider {
        ProviderId::Claude => ("claude_code_symbol", CLAUDE_CODE_SYMBOL),
        ProviderId::Antigravity => ("antigravity_symbol", ANTIGRAVITY_SYMBOL),
        ProviderId::Codex => ("openai_symbol", OPENAI_SYMBOL),
        ProviderId::OpenCode => ("opencode_symbol", OPENCODE_SYMBOL),
        ProviderId::Grok => ("grok_symbol", GROK_SYMBOL),
        ProviderId::Copilot => ("copilot_symbol", COPILOT_SYMBOL),
        // Local has no company behind it: its own mark serves both.
        ProviderId::Local => ("local_symbol", LOCAL_SYMBOL),
    };
    symbol(ctx, name, png)
}

/// A symbol as a texture, decoded and uploaded on first use.
pub(super) fn symbol(
    ctx: &egui::Context,
    name: &'static str,
    png: &[u8],
) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique(("symbol_texture", name));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let icon = eframe::icon_data::from_png_bytes(png)
        .map_err(|e| tracing::warn!("{name} not loaded: {e}"))
        .ok()?;
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    );
    let tex = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// A white mask of a symbol, cached like [`symbol`], for single-tone tinting.
fn mono_symbol(ctx: &egui::Context, name: &'static str, png: &[u8]) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique(("symbol_texture", name));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let image = monochrome_image(name, png)?;
    let tex = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// Converts a symbol PNG into a white alpha mask. Symbols on a transparent background use
/// their alpha (colors such as Google's G become one solid mark); opaque dark-background marks
/// (Anomaly) use luminance.
fn monochrome_image(name: &str, png: &[u8]) -> Option<egui::ColorImage> {
    let icon = eframe::icon_data::from_png_bytes(png)
        .map_err(|e| tracing::warn!("{name} not loaded: {e}"))
        .ok()?;
    let (pixels, _) = icon.rgba.as_chunks::<4>();
    let transparent = pixels.iter().any(|p| p[3] < 250);
    let mut rgba = Vec::with_capacity(icon.rgba.len());
    for p in pixels {
        let mask = if transparent {
            f32::from(p[3]) / 255.0
        } else {
            (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])) / 255.0
        };
        rgba.extend([255, 255, 255, (mask.clamp(0.0, 1.0) * 255.0).round() as u8]);
    }
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &rgba,
    ))
}

#[cfg(test)]
mod symbol_tests {
    use xade_core::ProviderId;

    #[test]
    fn every_company_symbol_has_a_cached_single_tone_mask() {
        let ctx = egui::Context::default();
        for p in [
            ProviderId::Claude,
            ProviderId::Antigravity,
            ProviderId::Codex,
            ProviderId::OpenCode,
            ProviderId::Grok,
            ProviderId::Copilot,
            ProviderId::Local,
        ] {
            let tex = super::company_symbol_mono(&ctx, p).expect("mono symbol");
            assert_eq!(tex.size(), [80, 80]);
            let again = super::company_symbol_mono(&ctx, p).expect("cached mono symbol");
            assert_eq!(tex.id(), again.id(), "mono symbol is cached");
            let (_, name, png) = super::company_source(p);
            let image = super::monochrome_image(name, png).expect("mono image");
            assert!(
                image.pixels.iter().all(|p| {
                    let [r, g, b, _] = p.to_array();
                    r == g && g == b
                }),
                "{p:?} mask is not single-tone"
            );
            assert!(
                image.pixels.iter().any(|p| p.a() > 0),
                "{p:?} mask is empty"
            );
            assert!(
                image.pixels.iter().any(|p| p.a() == 0),
                "{p:?} mask has no transparent background"
            );
        }
    }

    #[test]
    fn every_company_and_cli_symbol_decodes_into_its_own_cached_texture() {
        let ctx = egui::Context::default();
        let mut ids = std::collections::HashSet::new();
        for p in [
            ProviderId::Claude,
            ProviderId::Antigravity,
            ProviderId::Codex,
            ProviderId::OpenCode,
            ProviderId::Grok,
            ProviderId::Copilot,
            ProviderId::Local,
        ] {
            for load in [super::company_symbol, super::cli_symbol] {
                let tex = load(&ctx, p).expect("symbol");
                assert_eq!(tex.size(), [80, 80]);
                let again = load(&ctx, p).expect("cached second call");
                assert_eq!(tex.id(), again.id(), "cached, not reloaded");
                ids.insert(tex.id());
            }
        }
        // Claude, Antigravity, OpenCode, Grok and Copilot have distinct company + CLI marks; Codex shares OpenAI's,
        // and Local has one mark for both.
        assert_eq!(ids.len(), 12);
        assert_eq!(
            super::symbol_tint(ProviderId::Grok),
            crate::settings::theme::text()
        );
        assert_eq!(
            super::symbol_tint(ProviderId::Copilot),
            crate::settings::theme::text()
        );
        assert_eq!(
            super::company_symbol_tint(ProviderId::Copilot),
            crate::settings::theme::text()
        );
        assert_eq!(
            super::company_symbol_tint(ProviderId::Grok),
            crate::settings::theme::text()
        );
        assert_eq!(
            super::symbol_tint(ProviderId::OpenCode),
            crate::settings::theme::text()
        );
        assert_eq!(
            super::company_symbol_tint(ProviderId::OpenCode),
            egui::Color32::WHITE
        );
        assert_eq!(
            super::symbol_tint(ProviderId::Local),
            crate::settings::theme::text()
        );
        assert_eq!(
            super::company_symbol_tint(ProviderId::Local),
            crate::settings::theme::text()
        );
        assert_eq!(
            super::symbol_tint(ProviderId::Codex),
            crate::settings::theme::text()
        );
        assert_eq!(
            super::company_symbol_tint(ProviderId::Codex),
            crate::settings::theme::text()
        );
        assert_eq!(super::symbol_tint(ProviderId::Claude), egui::Color32::WHITE);
    }
}
