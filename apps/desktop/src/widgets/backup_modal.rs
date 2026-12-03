//! Confirm modal before importing a backup file: what it holds and what the import changes.

use crate::app::App;
use crate::theme;

/// Minimum width of the modal's content.
const MIN_WIDTH: f32 = 480.0;

/// `2026-12-03T10:11:32.5Z` as `2026-12-03 10:11 UTC`; text that is not a timestamp as it is.
fn exported_text(at: &str) -> String {
    match (at.get(..10), at.get(11..16)) {
        (Some(day), Some(time)) if at.len() > 16 => format!("{day} {time} UTC"),
        _ => at.to_string(),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Draws the modal when an import is pending; Import applies it, Cancel or Esc drops it.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(p) = app.pending_import.as_ref() else {
        return;
    };
    let lines = [
        format!(
            "Exported {} by Xade {}.",
            exported_text(p.exported_at()),
            p.app_version()
        ),
        format!(
            "{}, {} and {} to add.",
            plural(p.workspaces(), "workspace", "workspaces"),
            plural(p.sessions(), "session", "sessions"),
            plural(p.multi_sessions(), "multi-session", "multi-sessions"),
        ),
        format!(
            "{}, {}: added only where you have none.",
            plural(p.teams(), "saved team", "saved teams"),
            plural(p.memory_files(), "memory file", "memory files"),
        ),
        if p.has_settings() {
            "Settings replace your current ones; the current file is kept as settings.json.bak."
                .to_string()
        } else {
            "This backup has no settings; yours stay as they are.".to_string()
        },
    ];
    let (mut import, mut cancel) = (false, false);
    let resp =
        crate::widgets::modal(ctx, egui::Id::unique("confirm_import_backup")).show(ctx, |ui| {
            ui.set_min_width(MIN_WIDTH);
            ui.label(theme::title("Import backup?", 18.0));
            ui.add_space(6.0);
            for line in &lines {
                ui.label(line);
            }
            ui.add_space(6.0);
            ui.label(
                "Anything already in Xade is kept. Importing the same file again adds nothing.",
            );
            ui.add_space(12.0);
            crate::widgets::modal_actions(ui, |ui| {
                import = ui.button("Import").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
    if import {
        app.confirm_import();
    } else if cancel || resp.should_close() {
        app.pending_import = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_export_time_reads_as_day_and_minute() {
        assert_eq!(
            exported_text("2026-12-03T10:11:32.56583393Z"),
            "2026-12-03 10:11 UTC"
        );
        assert_eq!(exported_text("unknown"), "unknown");
        assert_eq!(exported_text(""), "");
    }

    #[test]
    fn counts_are_worded_in_the_singular_for_one() {
        assert_eq!(plural(1, "session", "sessions"), "1 session");
        assert_eq!(plural(0, "session", "sessions"), "0 sessions");
        assert_eq!(plural(2, "session", "sessions"), "2 sessions");
    }
}
