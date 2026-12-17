//! The Voice input setup dialog: the speech engine, the model and the language, all kept in
//! `settings.json`. Nothing downloads unless the user presses Download, and nothing starts
//! recording when the dialog closes.

use egui::RichText;

use crate::app::voice::{mac_denied_hint, EngineStatus, ENGINE_DOWNLOAD};
use crate::app::App;
use crate::settings::theme;
use crate::ui::controls;
use crate::ui::icons;
use crate::voice::capture::TestStatus;
use crate::voice::models::{self, ModelHint, ModelPreset};
use crate::voice::runtime;

const MB: u64 = 1024 * 1024;

/// The languages the picker offers by code, each in its own name; any other ISO code works from
/// `settings.json`.
pub(crate) const LANGUAGES: [(&str, &str); 14] = [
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
    install_engine: bool,
    use_model: Option<&'static str>,
    download: Option<&'static ModelPreset>,
    cancel_download: bool,
    pick_file: bool,
    language: Option<String>,
    toggle_test: bool,
}

/// Draws the dialog while `app.voice.setup_open`.
pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.voice.setup_open {
        return;
    }
    let v = &crate::i18n::t().voice;
    let mut close = false;
    let resp = crate::ui::modal(ctx, egui::Id::unique("voice_setup")).show(ctx, |ui| {
        ui.set_min_width(420.0);
        ui.set_max_width(620.0);
        close = crate::ui::modal_header(
            ui,
            theme::title(icons::with(icons::MIC, v.setup_title), 20.0),
        );
        ui.add_space(4.0);
        body(app, ui);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.add(controls::primary_button(v.done)).clicked() {
                close = true;
            }
        });
    });
    if close || resp.should_close() {
        app.voice.setup_open = false;
        // The test ends with the dialog, and the microphone is let go at once.
        app.stop_mic_test();
    }
}

/// The setup itself, as the dialog and the Settings window both show it: the engine, the model,
/// the language and the microphone test. What its buttons ask for is done at once.
pub fn body(app: &mut App, ui: &mut egui::Ui) {
    let v = &crate::i18n::t().voice;
    let mut act = Actions::default();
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
    ui.strong(v.mic_title);
    microphone_section(app, ui, &mut act);

    if act.recheck {
        app.check_voice_engine();
    }
    if act.install_engine {
        app.install_voice_engine();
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
    if act.toggle_test {
        if app.voice.test.running {
            app.stop_mic_test();
        } else {
            app.start_mic_test();
        }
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
            install_section(app, ui, act);
        }
    }
    if ui.button(icons::with(icons::RETRY, v.recheck)).clicked() {
        act.recheck = true;
    }
}

/// How to get the engine: a download Xade makes itself where there is a build to download, the
/// system's own way otherwise (and when the download failed).
fn install_section(app: &App, ui: &mut egui::Ui, act: &mut Actions) {
    let v = &crate::i18n::t().voice;
    let Some((spec, _)) = runtime::asset() else {
        ui.label(RichText::new(install_hint()).color(theme::text_muted()));
        return;
    };
    let installing = app
        .voice
        .download
        .as_ref()
        .filter(|d| d.preset == ENGINE_DOWNLOAD);
    ui.label(RichText::new(v.engine_install_note).color(theme::text_muted()));
    ui.horizontal(|ui| {
        if let Some(d) = installing {
            if ui.button(v.cancel_download).clicked() {
                act.cancel_download = true;
            }
            ui.label(RichText::new((v.downloading)(d.done / MB, d.total / MB)).small());
        } else if ui
            .add_enabled(
                app.voice.download.is_none(),
                egui::Button::new((v.install_engine)(spec.size_bytes / MB)),
            )
            .clicked()
        {
            act.install_engine = true;
        }
    });
    if let Some(d) = installing {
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
    if let Some(error) = &app.voice.engine_error {
        ui.colored_label(theme::danger(), (v.engine_install_failed)(error));
        ui.label(RichText::new(install_hint()).color(theme::text_muted()));
    }
}

fn models_section(app: &App, ui: &mut egui::Ui, act: &mut Actions) {
    let v = &crate::i18n::t().voice;
    let engine = app.voice.engine.as_ref();
    let chosen = app.config.voice_model.as_str();
    let downloading = app.voice.download.as_ref();
    egui::Grid::new("voice_models_grid")
        .num_columns(4)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            for preset in &models::PRESETS {
                let ready = engine.is_some_and(|e| e.downloaded.contains(&preset.id));
                let active = downloading.filter(|d| d.preset == preset.id);
                // A downloaded model is picked by its name; the others are indented as far as
                // a button's text, so the names share one left edge.
                if ready {
                    if ui
                        .selectable_label(chosen == preset.id, preset.label)
                        .clicked()
                    {
                        act.use_model = Some(preset.id);
                    }
                } else {
                    ui.horizontal(|ui| {
                        ui.add_space(ui.spacing().button_padding.x);
                        ui.label(preset.label);
                    });
                }
                ui.label(RichText::new(hint(preset)).color(theme::text_muted()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new((v.model_size)(preset.size_bytes / MB))
                            .color(theme::text_muted()),
                    );
                });
                if ready {
                    controls::badge(ui, v.model_ready, theme::ok());
                } else if let Some(d) = active {
                    ui.horizontal(|ui| {
                        if ui.button(v.cancel_download).clicked() {
                            act.cancel_download = true;
                        }
                        ui.label(RichText::new((v.downloading)(d.done / MB, d.total / MB)).small());
                    });
                } else if ui
                    .add_enabled(downloading.is_none(), egui::Button::new(v.download))
                    .clicked()
                {
                    act.download = Some(preset);
                }
                ui.end_row();
            }
        });
    if let Some(d) = downloading.filter(|d| models::preset(d.preset).is_some()) {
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

/// The default device and the live test: what the microphone is and whether sound arrives.
fn microphone_section(app: &App, ui: &mut egui::Ui, act: &mut Actions) {
    let v = &crate::i18n::t().voice;
    let test = &app.voice.test;
    if let Some(name) = &app.voice.default_input {
        ui.label((v.mic_default)(name));
    }
    ui.label(RichText::new(v.mic_default_note).color(theme::text_muted()));
    let busy = !app.voice.idle();
    let label = if test.running {
        v.mic_test_stop
    } else {
        v.mic_test
    };
    ui.horizontal(|ui| {
        if ui
            .add_enabled(test.running || !busy, egui::Button::new(label))
            .clicked()
        {
            act.toggle_test = true;
        }
        if test.opening {
            crate::ui::spinner(ui, 12.0);
            ui.label(RichText::new(v.mic_opening).color(theme::text_muted()));
        }
    });
    if let Some(error) = &test.error {
        ui.colored_label(theme::danger(), error);
    }
    let Some(diag) = test.diag.as_ref().filter(|_| test.running) else {
        return;
    };
    if let Some(device) = &diag.device {
        ui.label(
            RichText::new((v.mic_device)(
                &device.name,
                device.rate,
                device.channels,
                &device.format,
            ))
            .color(theme::text_muted()),
        );
    }
    level_bar(ui, test.level);
    let (text, color) = match diag.status(test.elapsed) {
        TestStatus::Error(reason) => ((v.mic_error)(&reason), theme::danger()),
        TestStatus::Receiving => (v.mic_receiving.to_string(), theme::ok()),
        TestStatus::OnlyZeros => (v.mic_only_zeros.to_string(), theme::warn()),
        TestStatus::NoCallbacks => (v.mic_no_callbacks.to_string(), theme::warn()),
        TestStatus::Listening => (v.mic_listening.to_string(), theme::text_muted()),
    };
    ui.label(RichText::new(text).color(color));
    if diag.status(test.elapsed) == TestStatus::OnlyZeros {
        let hint = if cfg!(target_os = "macos") {
            mac_denied_hint()
        } else {
            v.mic_denied
        };
        ui.label(RichText::new(hint).color(theme::text_muted()));
    }
    if diag.device_changed {
        ui.label(RichText::new(v.mic_device_changed).color(theme::warn()));
    }
}

/// A square meter: the level so far across a track.
fn level_bar(ui: &mut egui::Ui, level: f32) {
    let width = ui.available_width().min(360.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 8.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, theme::bg_panel());
    painter.rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.0, theme::border()),
        egui::StrokeKind::Inside,
    );
    let mut filled = rect;
    filled.set_width(rect.width() * level.clamp(0.0, 1.0));
    painter.rect_filled(filled, 0.0, theme::accent());
}
