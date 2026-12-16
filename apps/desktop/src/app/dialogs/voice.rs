//! The Voice input setup dialog: the speech engine, the model and the language, all kept in
//! `settings.json`. Nothing downloads unless the user presses Download, and nothing starts
//! recording when the dialog closes.

use egui::RichText;

use crate::app::voice::EngineStatus;
use crate::app::App;
use crate::settings::theme;
use crate::ui::controls;
use crate::ui::icons;
use crate::voice::models::{self, ModelHint, ModelPreset};

const MB: u64 = 1024 * 1024;

/// The languages the picker offers by code, each in its own name; any other ISO code works from
/// `settings.json`.
const LANGUAGES: [(&str, &str); 14] = [
    ("en", "English"),
    ("es", "Español"),
    ("pl", "Polski"),
    ("zh", "中文"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("nl", "Nederlands"),
    ("ru", "Русский"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("ar", "العربية"),
    ("hi", "हिन्दी"),
];

/// What the engine needs installing, for this operating system.
pub fn install_hint() -> &'static str {
    let v = &crate::i18n::t().voice;
    if cfg!(target_os = "macos") {
        v.install_mac
    } else if cfg!(target_os = "windows") {
        v.install_windows
    } else {
        v.install_linux
    }
}

/// Where voice input stands, for the Status dialog: text and color.
pub fn status_line(engine: Option<&EngineStatus>) -> (&'static str, egui::Color32) {
    let v = &crate::i18n::t().voice;
    match engine {
        None => (v.status_checking, theme::text_muted()),
        Some(e) if e.ready() => (v.status_ready, theme::ok()),
        Some(e) if e.cli.is_none() => (v.status_no_engine, theme::warn()),
        Some(_) => (v.status_no_model, theme::warn()),
    }
}

fn hint(preset: &ModelPreset) -> &'static str {
    let v = &crate::i18n::t().voice;
    match preset.hint {
        ModelHint::Balanced => v.hint_balanced,
        ModelHint::Accurate => v.hint_accurate,
        ModelHint::Light => v.hint_light,
    }
}

/// What the dialog's buttons asked for in one frame.
#[derive(Default)]
struct Actions {
    recheck: bool,
    use_model: Option<&'static str>,
    download: Option<&'static ModelPreset>,
    cancel_download: bool,
    pick_file: bool,
    language: Option<String>,
    close: bool,
}

/// Draws the dialog while `app.voice.setup_open`.
pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.voice.setup_open {
        return;
    }
    let v = &crate::i18n::t().voice;
    let mut act = Actions::default();
    let resp = crate::ui::modal(ctx, egui::Id::unique("voice_setup")).show(ctx, |ui| {
        ui.set_min_width(420.0);
        ui.set_max_width(560.0);
        act.close = crate::ui::modal_header(
            ui,
            theme::title(icons::with(icons::MIC, v.setup_title), 20.0),
        );
        ui.add_space(4.0);
        ui.label(RichText::new(v.local_note).color(theme::text_muted()));

        ui.add_space(12.0);
        ui.strong(v.engine_title);
        engine_section(app, ui, &mut act);

        ui.add_space(12.0);
        ui.strong(v.models_title);
        models_section(app, ui, &mut act);

        ui.add_space(12.0);
        ui.strong(v.language_title);
        language_section(app, ui, &mut act);

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.add(controls::primary_button(v.done)).clicked() {
                act.close = true;
            }
        });
    });
    if act.recheck {
        app.check_voice_engine();
    }
    if let Some(id) = act.use_model {
        app.set_voice_model(id.to_string());
    }
    if let Some(preset) = act.download {
        app.download_voice_model(preset);
    }
    if act.cancel_download {
        app.cancel_voice_download();
    }
    if act.pick_file {
        app.pick_voice_model();
    }
    if let Some(language) = act.language {
        app.set_voice_language(language);
    }
    if act.close || resp.should_close() {
        app.voice.setup_open = false;
    }
}

fn engine_section(app: &App, ui: &mut egui::Ui, act: &mut Actions) {
    let v = &crate::i18n::t().voice;
    match app.voice.engine.as_ref() {
        None => {
            ui.horizontal(|ui| {
                crate::ui::spinner(ui, 12.0);
                ui.label(RichText::new(v.status_checking).color(theme::text_muted()));
            });
        }
        Some(EngineStatus { cli: Some(cli), .. }) => {
            ui.label(
                RichText::new((v.engine_found)(&cli.display().to_string())).color(theme::ok()),
            );
        }
        Some(_) => {
            ui.label(RichText::new(v.engine_missing).color(theme::warn()));
            ui.label(RichText::new(install_hint()).color(theme::text_muted()));
        }
    }
    if ui.button(icons::with(icons::RETRY, v.recheck)).clicked() {
        act.recheck = true;
    }
}

fn models_section(app: &App, ui: &mut egui::Ui, act: &mut Actions) {
    let v = &crate::i18n::t().voice;
    let engine = app.voice.engine.as_ref();
    let chosen = app.config.voice_model.as_str();
    let downloading = app.voice.download.as_ref();
    for preset in &models::PRESETS {
        let ready = engine.is_some_and(|e| e.downloaded.contains(&preset.id));
        let active = downloading.filter(|d| d.preset == preset.id);
        ui.horizontal(|ui| {
            let label = format!("{}  ·  {}", preset.label, hint(preset));
            if ready {
                // A downloaded model is picked by its name.
                if ui.selectable_label(chosen == preset.id, label).clicked() {
                    act.use_model = Some(preset.id);
                }
                controls::badge(ui, v.model_ready, theme::ok());
            } else {
                ui.label(label);
            }
            ui.label(
                RichText::new((v.model_size)(preset.size_bytes / MB)).color(theme::text_muted()),
            );
            if ready {
                return;
            }
            if let Some(d) = active {
                if ui.button(v.cancel_download).clicked() {
                    act.cancel_download = true;
                }
                ui.label(RichText::new((v.downloading)(d.done / MB, d.total / MB)).small());
            } else if ui
                .add_enabled(downloading.is_none(), egui::Button::new(v.download))
                .clicked()
            {
                act.download = Some(preset);
            }
        });
        if let Some(d) = active {
            let fraction = if d.total == 0 {
                0.0
            } else {
                d.done as f32 / d.total as f32
            };
            ui.add(
                egui::ProgressBar::new(fraction.clamp(0.0, 1.0))
                    .desired_height(8.0)
                    .corner_radius(egui::CornerRadius::ZERO)
                    .animate(false)
                    .fill(theme::accent()),
            );
        }
    }
    if let Some(error) = &app.voice.download_error {
        ui.colored_label(theme::danger(), (v.download_failed)(error));
    }
    if models::preset(chosen).is_none() {
        ui.label(RichText::new((v.custom_model)(chosen)).color(theme::text_muted()));
    }
    if ui.button(v.use_file).clicked() {
        act.pick_file = true;
    }
}

fn language_section(app: &App, ui: &mut egui::Ui, act: &mut Actions) {
    let v = &crate::i18n::t().voice;
    let current = app.config.voice_language.as_str();
    let name = |code: &str| {
        if code == "auto" {
            v.language_auto.to_string()
        } else {
            LANGUAGES
                .iter()
                .find(|(c, _)| *c == code)
                .map_or_else(|| code.to_string(), |(_, n)| (*n).to_string())
        }
    };
    egui::ComboBox::from_id_salt("voice_language")
        .selected_text(name(current))
        .show_ui(ui, |ui| {
            let mut pick = |ui: &mut egui::Ui, code: &str| {
                if ui.selectable_label(current == code, name(code)).clicked() {
                    act.language = Some(code.to_string());
                }
            };
            pick(ui, "auto");
            for (code, _) in LANGUAGES {
                pick(ui, code);
            }
        });
}
