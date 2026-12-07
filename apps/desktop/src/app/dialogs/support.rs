//! Support dialog (star, newsletter, share, feedback) and the project's outbound links.

use egui::RichText;

use crate::app::App;
use crate::settings::theme;
use crate::ui::controls;
use crate::ui::icons;

const REPO: &str = env!("CARGO_PKG_REPOSITORY");
const SITE_URL: &str = "https://xade.pro/";
const NEWSLETTER_URL: &str = "https://xade.pro/newsletter/";
const REMOTE_RELAY_URL: &str = "https://xade.pro/newsletter/#remote-relay";
const SHARE_X_URL: &str = "https://x.com/intent/post?text=Xade%3A%20a%20team%20of%20coding%20agents%20in%20one%20window.%20Free%2C%20open%20source%2C%20native%20Rust.&url=https%3A%2F%2Fxade.pro%2F";

fn open(ctx: &egui::Context, url: &str) {
    ctx.open_url(egui::OpenUrl::new_tab(url));
}

/// Opens the website's Remote Relay waitlist.
pub(crate) fn open_remote_relay(ctx: &egui::Context) {
    open(ctx, REMOTE_RELAY_URL);
}

/// A button that opens `url`, shown on hover so the user knows where it goes.
fn link_button(ui: &mut egui::Ui, button: egui::Button<'_>, url: &str) {
    if ui.add(button).on_hover_text(url).clicked() {
        open(ui.ctx(), url);
    }
}

/// Draws the dialog while `app.support_open`; Close, Esc or a click outside closes it.
pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.support_open {
        return;
    }
    let t = &crate::i18n::t().app;
    let copied = egui::Id::unique("support_copied");
    let mut close = false;
    let resp = crate::ui::modal(ctx, egui::Id::unique("support")).show(ctx, |ui| {
        ui.set_width(420.0);
        ui.label(theme::title(
            icons::with(icons::SUPPORT, t.support_title),
            20.0,
        ));
        ui.add_space(8.0);
        ui.label(t.support_intro);
        ui.hyperlink(REPO);
        ui.add_space(8.0);
        let star = controls::primary_button(icons::with(icons::STAR, t.support_star));
        link_button(ui, star, REPO);

        ui.add_space(8.0);
        ui.separator();
        ui.label(RichText::new(t.support_newsletter_note).color(theme::text_muted()));
        let subscribe = egui::Button::new(icons::with(icons::NEWSLETTER, t.support_subscribe));
        link_button(ui, subscribe, NEWSLETTER_URL);

        ui.add_space(8.0);
        ui.separator();
        ui.label(RichText::new(t.support_share_note).color(theme::text_muted()));
        ui.horizontal(|ui| {
            let done = ui.data(|d| d.get_temp::<bool>(copied)).unwrap_or(false);
            let label = if done {
                icons::with(icons::APPROVE, t.support_copied)
            } else {
                icons::with(icons::COPY, t.support_copy_link)
            };
            if ui.button(label).on_hover_text(SITE_URL).clicked() {
                ui.ctx().copy_text(SITE_URL.to_owned());
                ui.data_mut(|d| d.insert_temp(copied, true));
            }
            let share = egui::Button::new(icons::with(icons::EXTERNAL_LINK, t.support_share_x));
            link_button(ui, share, SHARE_X_URL);
        });

        ui.add_space(8.0);
        ui.separator();
        ui.label(RichText::new(t.support_feedback_note).color(theme::text_muted()));
        let feedback = egui::Button::new(icons::with(icons::BUG, t.support_feedback));
        link_button(ui, feedback, &format!("{REPO}/issues"));

        ui.add_space(12.0);
        close = ui.button(t.dialog_close).clicked();
    });
    if close || resp.should_close() {
        app.support_open = false;
        ctx.data_mut(|d| d.remove::<bool>(copied));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn offers_every_way_to_help_and_closes_on_escape() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-support-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        app.support_open = true;
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events,
                ..Default::default()
            };
            let out = ctx.run_pass(input, |ctx| show(app, ctx));
            let mut texts = Vec::new();
            fn walk(s: &egui::Shape, v: &mut Vec<String>) {
                match s {
                    egui::Shape::Text(t) => v.push(t.galley.text().to_string()),
                    egui::Shape::Vec(l) => l.iter().for_each(|s| walk(s, v)),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
            out.drop_without_applying_deltas();
            texts
        };
        frame(&mut app, vec![]);
        let texts = frame(&mut app, vec![]);
        let t = &crate::i18n::EN.app;
        for label in [
            t.support_star,
            t.support_subscribe,
            t.support_copy_link,
            t.support_share_x,
            t.support_feedback,
        ] {
            assert!(texts.iter().any(|s| s.contains(label)), "missing {label}");
        }
        frame(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!app.support_open);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
