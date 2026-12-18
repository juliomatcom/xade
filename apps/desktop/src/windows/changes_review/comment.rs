//! Commenting on a finding: the icon at the right edge of a finding's row, and the popup where the
//! comment is edited before it is posted on the PR's diff.

use egui::{pos2, vec2, Rect, RichText, Sense, Ui};

use super::state::{ChangesReviewState, CommentPhase};
use super::ViewAction;
use crate::i18n;
use crate::settings::theme;
use crate::ui::{controls, icons};

/// Side of the icon button, and the room a row leaves for it.
pub const SIDE: f32 = 18.0;
pub const ROOM: f32 = SIDE + 6.0;
/// The longest comment GitHub takes is 65 536 characters; this stays well under it.
const MAX_CHARS: usize = 60_000;

/// The comment icon at the right edge of `row` (the finding's whole row); true when clicked. A
/// finding that was already posted shows a check instead, which does nothing.
pub fn button(ui: &mut Ui, row: Rect, id: egui::Id, posted: bool) -> bool {
    let t = &i18n::t().windows;
    let rect = Rect::from_min_size(pos2(row.right() - SIDE, row.top()), vec2(SIDE, SIDE));
    let tip = if posted {
        t.pr_comment_posted
    } else {
        t.pr_comment_tip
    };
    let resp = ui.interact(
        rect,
        id,
        if posted {
            Sense::hover()
        } else {
            Sense::click()
        },
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !posted, tip));
    let (glyph, color) = if posted {
        (icons::APPROVE, theme::ok())
    } else if resp.hovered() {
        (icons::COMMENT, theme::text())
    } else {
        (icons::COMMENT, theme::text_muted())
    };
    if resp.hovered() && !posted {
        ui.painter()
            .rect_filled(rect, 0.0, theme::text().gamma_multiply(0.1));
    }
    let size = egui::TextStyle::Button.resolve(ui.style()).size;
    controls::paint_centered_glyph(ui, rect, glyph, size, color);
    resp.on_hover_text(tip).clicked() && !posted
}

/// The popup of the comment being written, while there is one. Post (or Cmd/Ctrl+Enter) sends the
/// text as it stands; Cancel or Esc drops it. A click outside does not: a text that took a moment
/// to write is not lost by a slip.
pub fn popup(
    ctx: &egui::Context,
    id: egui::Id,
    state: &mut ChangesReviewState,
) -> Option<ViewAction> {
    // The caret starts in the text once per popup: the mark is cleared while there is none.
    let first = id.with("focused");
    let Some(draft) = state.comment.as_mut() else {
        ctx.data_mut(|d| d.remove::<bool>(first));
        return None;
    };
    let t = &i18n::t().windows;
    let sending = draft.phase == CommentPhase::Sending;
    let (mut post, mut cancel) = (false, false);
    crate::ui::modal(ctx, id).show(ctx, |ui| {
        ui.set_width(540.0);
        ui.label(theme::title(t.pr_comment_title, 18.0));
        ui.add_space(2.0);
        ui.label(
            RichText::new(format!("{}:{}", draft.path, draft.line))
                .small()
                .monospace()
                .color(theme::text_muted()),
        );
        ui.add_space(8.0);
        let edit = ui.add_enabled(
            !sending,
            egui::TextEdit::multiline(&mut draft.text)
                .desired_rows(7)
                .desired_width(f32::INFINITY)
                .hint_text(t.pr_comment_tip)
                .char_limit(MAX_CHARS),
        );
        if !sending && ui.data(|d| d.get_temp::<bool>(first)).is_none() {
            edit.request_focus();
            ui.data_mut(|d| d.insert_temp(first, true));
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(t.pr_comment_hint)
                .small()
                .color(theme::text_muted()),
        );
        if let CommentPhase::Failed(why) = &draft.phase {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new((t.pr_comment_failed)(why))
                        .small()
                        .color(theme::danger()),
                )
                .wrap(),
            );
        }
        ui.add_space(12.0);
        let empty = draft.text.trim().is_empty();
        crate::ui::modal_actions(ui, |ui| {
            let label = if sending {
                t.pr_comment_posting
            } else {
                t.pr_comment_post
            };
            post = ui
                .add_enabled(
                    !sending && !empty,
                    egui::Button::new(
                        RichText::new(icons::with(icons::COMMENT, label)).color(theme::bg_app()),
                    )
                    .fill(theme::accent()),
                )
                .clicked();
            if sending {
                crate::ui::spinner(ui, 12.0);
            }
            cancel = ui
                .add_enabled(!sending, egui::Button::new(i18n::t().app.dialog_cancel))
                .clicked();
        });
    });
    let (esc, send_key) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::Escape),
            i.modifiers.command && i.key_pressed(egui::Key::Enter),
        )
    });
    if cancel || esc {
        state.close_comment();
        return None;
    }
    if post || send_key {
        return state.send_comment().map(ViewAction::PostComment);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::changes_review::source::{DiffSource, LineComment};
    use crate::workspace::changes_review::{CompareSpec, Review};
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    struct Window {
        state: ChangesReviewState,
        out: Option<ViewAction>,
    }

    fn open() -> Harness<'static, Window> {
        let mut state = ChangesReviewState::default();
        let gen = state.start(&CompareSpec::WorkingTree);
        state.finish(
            gen,
            Ok(Review {
                repo_root: "/r".into(),
                analyzed_dir: "/r".into(),
                source_label: String::new(),
                pr_state: None,
                pr_url: "https://github.com/o/r/pull/7".into(),
                pr_head: "a".repeat(40),
                pr_approved: None,
                context: String::new(),
                pr_body: String::new(),
                files: Vec::new(),
                hidden: Vec::new(),
                diffs: DiffSource::default(),
            }),
        );
        state.open_comment("a.rs", 3, "Null check missing.");
        let mut h = Harness::builder()
            .with_size([800.0, 600.0])
            .with_context_setup(crate::settings::theme::apply)
            .build_ui_state(
                |ui, w: &mut Window| {
                    let id = ui.make_persistent_id("c");
                    if let Some(a) = popup(ui.ctx(), id, &mut w.state) {
                        w.out = Some(a);
                    }
                },
                Window { state, out: None },
            );
        h.run();
        h
    }

    #[test]
    fn post_sends_the_edited_text_once_and_cancel_sends_nothing() {
        let t = &i18n::t().windows;
        let mut h = open();
        assert!(h.query_by_label(t.pr_comment_title).is_some());
        h.state_mut().state.comment.as_mut().unwrap().text = "Please add the check.".into();
        h.run();
        h.get_by_label_contains(t.pr_comment_post).click();
        h.run();
        assert_eq!(
            h.state().out,
            Some(ViewAction::PostComment(LineComment {
                url: "https://github.com/o/r/pull/7".into(),
                head: "a".repeat(40),
                path: "a.rs".into(),
                line: 3,
                body: "Please add the check.".into(),
            }))
        );
        // It is on its way: the popup stays, says so, and cannot be sent or closed again.
        assert!(h.query_by_label_contains(t.pr_comment_posting).is_some());
        h.state_mut().out = None;
        h.run();
        assert_eq!(h.state().out, None);

        let mut h = open();
        h.get_by_label(i18n::t().app.dialog_cancel).click();
        h.run();
        assert_eq!(h.state().out, None);
        assert!(h.state().state.comment.is_none());
    }

    #[test]
    fn an_empty_text_cannot_be_posted() {
        let mut h = open();
        h.state_mut().state.comment.as_mut().unwrap().text = "  ".into();
        h.run();
        h.get_by_label_contains(i18n::t().windows.pr_comment_post)
            .click();
        h.run();
        assert_eq!(h.state().out, None);
    }
}
