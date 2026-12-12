//! Message bubbles and the assistant and user rows.

use super::*;

/// User messages longer than this many lines show a head and a "Show all" toggle.
pub(super) const USER_PREVIEW_LINES: usize = 2;

/// Corner radius of a chat bubble, rounded in an otherwise square UI.
pub(super) const BUBBLE_RADIUS: u8 = 12;

/// Width and height of the bubble's tail.
pub(super) const BUBBLE_TAIL: egui::Vec2 = egui::vec2(8.0, 10.0);

/// Share of the width left empty on the side opposite the tail.
pub(super) const BUBBLE_INDENT: f32 = 0.15;

/// Which edge of a bubble carries its tail, and so which side of the chat it sits on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tail {
    Left,
    Right,
}

/// Draws the wedge that makes a bubble read as speech: from its sharp top corner out to the
/// side and back down the edge, filled like the bubble with its border on the outer sides.
pub(super) fn paint_bubble_tail(
    ui: &egui::Ui,
    bubble: egui::Rect,
    tail: Tail,
    fill: Color32,
    border: Color32,
) {
    let (edge, out) = match tail {
        Tail::Right => (bubble.right(), 1.0),
        Tail::Left => (bubble.left(), -1.0),
    };
    let top = bubble.top();
    let inner = edge - out;
    let base = egui::pos2(edge, top + BUBBLE_TAIL.y);
    let tip = egui::pos2(edge + out * BUBBLE_TAIL.x, top + 0.5);
    let painter = ui.painter();
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(inner, top + 0.5),
            tip,
            base,
            egui::pos2(inner, base.y),
        ],
        fill,
        egui::Stroke::NONE,
    ));
    // Open the bubble's own border where the tail joins it, then stroke the tail's two sides.
    painter.rect_filled(
        egui::Rect::from_two_pos(
            egui::pos2(inner, top + 1.0),
            egui::pos2(edge + out * 0.5, base.y - 0.5),
        ),
        0.0,
        fill,
    );
    painter.add(egui::Shape::line(
        vec![egui::pos2(inner, top + 0.5), tip, base],
        egui::Stroke::new(1.0, border),
    ));
}

/// A chat bubble shared by single and multi-session chats: rounded, with a tail on one edge and
/// an empty margin on the other. `body` draws the content, stacked vertically.
pub(crate) fn bubble<R>(
    ui: &mut egui::Ui,
    tail: Tail,
    fill: Color32,
    border: Color32,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let indent = ui.available_width() * BUBBLE_INDENT;
    // The corner the tail continues from stays sharp.
    let (nw, ne) = match tail {
        Tail::Right => (BUBBLE_RADIUS, 0),
        Tail::Left => (0, BUBBLE_RADIUS),
    };
    ui.horizontal_top(|ui| {
        ui.add_space(match tail {
            Tail::Right => indent,
            Tail::Left => BUBBLE_TAIL.x,
        });
        let framed = egui::Frame::new()
            .fill(fill)
            .stroke(egui::Stroke::new(1.0, border))
            .corner_radius(egui::CornerRadius {
                nw,
                ne,
                sw: BUBBLE_RADIUS,
                se: BUBBLE_RADIUS,
            })
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                let room = match tail {
                    Tail::Right => BUBBLE_TAIL.x,
                    Tail::Left => indent,
                };
                ui.set_width((ui.available_width() - room).max(0.0));
                // The row is a horizontal layout; the bubble's own content stacks vertically.
                ui.vertical(body).inner
            });
        paint_bubble_tail(ui, framed.response.rect, tail, fill, border);
        framed.inner
    })
    .inner
}

pub(super) fn user_bubble(
    ui: &mut egui::Ui,
    cache: &mut CommonMarkCache,
    links: &mut PathLinks,
    media: &crate::chat::media::MediaCache,
    cwd: &Path,
    m: &Message,
    find: Option<&mut crate::workspace::find::ChatFind>,
) -> Option<ChatLink> {
    let t = &crate::i18n::t().chat;
    let total = m.content_text.lines().count();
    let long = total > USER_PREVIEW_LINES;
    let open_id = egui::Id::unique(("user_expanded", m.id));
    let open = long && ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    bubble(
        ui,
        Tail::Right,
        theme::bg_raised(),
        theme::border_light(),
        |ui| {
            if let Some(sender) = &m.sender_handle {
                ui.label(
                    RichText::new((t.bubble_broadcast_from)(sender))
                        .small()
                        .strong()
                        .color(theme::accent()),
                );
            }
            if let Some(d) = Delivery::of(m) {
                let (label, color) = match d {
                    Delivery::Queued => (t.bubble_queued, theme::text_muted()),
                    Delivery::Steered => (t.bubble_steering, theme::warn()),
                };
                ui.label(RichText::new(label).small().strong().color(color));
            }
            let shown = if long && !open {
                let cut = m
                    .content_text
                    .match_indices('\n')
                    .nth(USER_PREVIEW_LINES - 1)
                    .map_or(m.content_text.len(), |(i, _)| i);
                &m.content_text[..cut]
            } else {
                m.content_text.as_str()
            };
            let clicked = links.markdown(ui, cache, cwd, m.id, shown, find);
            if long {
                let label = if open {
                    t.bubble_show_less.to_string()
                } else {
                    (t.bubble_show_all)(total)
                };
                if ui.small_button(label).clicked() {
                    ui.data_mut(|d| d.insert_temp(open_id, !open));
                }
            }
            crate::chat::rich::message::attached_image_previews(
                ui,
                cache,
                media,
                cwd,
                m.id,
                &m.content_text,
            );
            clicked
        },
    )
}

/// The id segment `index` of a multi-session message's rich blocks go by.
pub(crate) fn segment_id(message: uuid::Uuid, index: usize) -> uuid::Uuid {
    uuid::Uuid::from_u128(message.as_u128().wrapping_add(index as u128))
}

#[derive(Default)]
pub(super) struct Broadcasts;

impl egui::cache::ComputerMut<&str, std::sync::Arc<Vec<xade_core::TextSegment>>> for Broadcasts {
    fn compute(&mut self, text: &str) -> std::sync::Arc<Vec<xade_core::TextSegment>> {
        std::sync::Arc::new(xade_core::split_broadcast_segments(text))
    }
}

/// Renders an assistant message in a multi-session member tab, framing `<broadcast>` segments
/// distinctly from user-only plain text.
pub(super) fn render_multi_assistant(
    ui: &mut egui::Ui,
    view: &mut RichView<'_>,
    chat: &Chat<'_>,
    id: uuid::Uuid,
    text: &str,
    (sender, team_handles): (&str, &[String]),
) -> Option<ChatLink> {
    let segs = ui.memory_mut(|m| {
        m.caches
            .cache::<egui::cache::FrameCache<std::sync::Arc<Vec<xade_core::TextSegment>>, Broadcasts>>()
            .get(text)
            .clone()
    });
    if segs.is_empty() {
        return card::message(ui, view, chat, id, text);
    }
    let mut clicked = None;
    for (idx, seg) in segs.iter().enumerate() {
        let seg_id = segment_id(id, idx);
        let seg_clicked = match seg {
            xade_core::TextSegment::Plain(body) => card::message(ui, view, chat, seg_id, body),
            xade_core::TextSegment::Broadcast {
                targets,
                content: body,
            } => {
                // The label shows who actually received it: a typo or self-target reaches all.
                let targets = xade_core::resolve_targets(targets, team_handles, sender);
                egui::Frame::new()
                    .fill(theme::broadcast_bg())
                    .stroke(egui::Stroke::new(1.0, theme::broadcast_border()))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(if targets.is_empty() {
                                crate::i18n::t().chat.bubble_broadcast_to.to_string()
                            } else {
                                (crate::i18n::t().chat.bubble_broadcast_to_members)(
                                    &crate::windows::multi::handles_label(&targets),
                                )
                            })
                            .small()
                            .strong()
                            .color(theme::text_muted()),
                        );
                        view.message(ui, seg_id, body)
                    })
                    .inner
            }
        };
        if clicked.is_none() {
            clicked = seg_clicked;
        }
        if idx + 1 < segs.len() {
            ui.add_space(4.0);
        }
    }
    clicked
}

/// Whose avatar an assistant message gets: its own provider (copied fork history), else the
/// session's.
pub(super) fn avatar_provider(m: &Message, session: ProviderId) -> ProviderId {
    m.provider_id.unwrap_or(session)
}

/// Above a guest's review: who wrote it, tagged so it reads as a review of the changes.
pub(super) fn review_header(ui: &mut egui::Ui, m: &Message, names: &[(ProviderId, &'static str)]) {
    let fallback = crate::i18n::t().windows.session_agent_fallback;
    let name = m
        .provider_id
        .and_then(|id| names.iter().find(|(p, _)| *p == id))
        .map_or(fallback, |(_, name)| *name);
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).strong());
        crate::ui::controls::badge(ui, crate::i18n::t().chat.review_badge, theme::text_muted());
        // What the review spent; absent for old reviews and providers that report none.
        if let Some(u) = xade_runtime::parse_review_usage(m.tool_payload_json.as_deref()) {
            let tokens = crate::chat::composer::fmt_tokens(u.total());
            ui.label(
                RichText::new((crate::i18n::t().chat.review_tokens)(&tokens))
                    .small()
                    .color(theme::text_muted()),
            )
            .on_hover_text(crate::chat::composer::breakdown(
                u.input_tokens,
                u.output_tokens,
                u.cache_read_tokens,
            ));
        }
    });
}

/// Below a guest's review: the prompt its reviewer suggests, if it kept one, in a square block
/// with a button; returns the prompt when the button was clicked.
pub(super) fn suggested_prompt_card(ui: &mut egui::Ui, m: &Message) -> Option<String> {
    let prompt = xade_runtime::parse_review_suggested_prompt(m.tool_payload_json.as_deref())?;
    let t = &crate::i18n::t().chat;
    let mut used = false;
    ui.add_space(6.0);
    egui::Frame::new()
        .fill(theme::bg_raised())
        .stroke(egui::Stroke::new(1.0, theme::border()))
        .corner_radius(egui::CornerRadius::ZERO)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(t.suggested_prompt_title)
                    .small()
                    .strong()
                    .color(theme::text_muted()),
            );
            ui.add_space(2.0);
            ui.label(&prompt);
            ui.add_space(4.0);
            used = ui
                .add(crate::ui::controls::secondary_button(
                    t.suggested_prompt_use,
                ))
                .clicked();
        });
    used.then_some(prompt)
}

/// Side of the CLI mark beside a message.
pub(crate) const AVATAR: f32 = 20.0;

/// The assistant avatar beside `body`, which draws the text.
pub(super) fn assistant(
    ui: &mut egui::Ui,
    provider: ProviderId,
    body: impl FnOnce(&mut egui::Ui) -> Option<ChatLink>,
) -> Option<ChatLink> {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(AVATAR), egui::Sense::hover());
        if let Some(tex) = cli_symbol(ui.ctx(), provider) {
            egui::Image::new(&tex)
                .tint(symbol_tint(provider))
                .paint_at(ui, rect);
        }
        ui.vertical(body).inner
    })
    .inner
}
