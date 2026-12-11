//! Context window ring and the token and usage text.

use std::time::Duration;

use egui::RichText;
use xade_core::UsageTotals;

use crate::settings::theme;

const DONUT_SIZE: f32 = 20.0;
const DONUT_STROKE: f32 = 4.5;
/// Seconds per rotation of the activity arc while a turn runs.
const SPIN_PERIOD: f64 = 1.6;
/// Fraction of the ring covered by the rotating activity arc.
const SPIN_SPAN: f32 = 0.28;
/// Redraw interval while the working arc is on screen.
const SPIN_FRAME: Duration = Duration::from_millis(50);

/// Share of the context window in use; `None` while the window size is unknown.
fn context_fraction(u: &UsageTotals) -> Option<f32> {
    (u.context_window_max > 0).then(|| {
        (u.context_tokens_used as f64 / u.context_window_max as f64).clamp(0.0, 1.0) as f32
    })
}

/// Points along a clockwise arc from `from` to `to` (fractions of a turn from the top).
fn arc_segment(center: egui::Pos2, radius: f32, from: f32, to: f32) -> Vec<egui::Pos2> {
    let span = (to - from).max(0.0);
    let steps = ((span * 64.0).ceil() as usize).max(2);
    (0..=steps)
        .map(|i| {
            let frac = from + span * i as f32 / steps as f32;
            let angle = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac;
            center + radius * egui::vec2(angle.cos(), angle.sin())
        })
        .collect()
}

/// Points along a clockwise arc from the top covering `fraction` of the circle.
fn arc_points(center: egui::Pos2, radius: f32, fraction: f32) -> Vec<egui::Pos2> {
    arc_segment(center, radius, 0.0, fraction)
}

/// Non-overlapping points around the full circle for `Shape::closed_line` (`StrokeKind::Middle`,
/// matching `Shape::line` identically — unlike `Painter::circle_stroke`, which strokes outside).
fn circle_points(center: egui::Pos2, radius: f32) -> Vec<egui::Pos2> {
    const STEPS: usize = 64;
    (0..STEPS)
        .map(|i| {
            let angle =
                -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * i as f32 / STEPS as f32;
            center + radius * egui::vec2(angle.cos(), angle.sin())
        })
        .collect()
}

/// The context ring and token totals, right-aligned in the rest of the row; the text is cut with
/// "…" when narrow (never a second row) and shows in full on hover. While `working`, the ring
/// animates to signal that metrics update when the turn completes.
pub(crate) fn session_stats(ui: &mut egui::Ui, u: &UsageTotals, working: bool) {
    // Right-aligned into less than the ring's width, they would draw over the controls.
    if ui.available_width() < DONUT_SIZE {
        return;
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        context_donut(ui, u, working);
        let stats = usage_text(u);
        let tip = if working {
            (crate::i18n::t().chat.meters_updating)(&stats)
        } else {
            stats.clone()
        };
        ui.add(
            egui::Label::new(RichText::new(&stats).small().color(theme::text_muted())).truncate(),
        )
        .on_hover_text(tip);
    });
}

/// The context window as a small ring; the numbers show on hover. While `working`, a full-width
/// activity arc orbits on the exact same ring geometry.
fn context_donut(ui: &mut egui::Ui, u: &UsageTotals, working: bool) {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(DONUT_SIZE, DONUT_SIZE), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let center = rect.center();
        let radius = (DONUT_SIZE - DONUT_STROKE) / 2.0;
        let painter = ui.painter();
        let track = egui::Stroke::new(DONUT_STROKE, theme::border_strong());
        if working {
            let head = (ui.input(|i| i.time) / SPIN_PERIOD).rem_euclid(1.0) as f32;
            // Disjoint arcs on the same radius and stroke width prevent radial offset or fringing.
            painter.add(egui::Shape::line(
                arc_segment(center, radius, head + SPIN_SPAN, head + 1.0),
                track,
            ));
            painter.add(egui::Shape::line(
                arc_segment(center, radius, head, head + SPIN_SPAN),
                egui::Stroke::new(DONUT_STROKE, theme::accent()),
            ));
            ui.ctx().request_repaint_after(SPIN_FRAME);
        } else {
            match context_fraction(u).filter(|f| *f >= 0.005) {
                None => {
                    painter.add(egui::Shape::closed_line(
                        circle_points(center, radius),
                        track,
                    ));
                }
                Some(f) if f >= 1.0 => {
                    painter.add(egui::Shape::closed_line(
                        circle_points(center, radius),
                        egui::Stroke::new(DONUT_STROKE, theme::usage_color(1.0)),
                    ));
                }
                Some(f) => {
                    // Draw track and fill as disjoint arcs so the track never fringes behind the fill.
                    painter.add(egui::Shape::line(
                        arc_segment(center, radius, f, 1.0),
                        track,
                    ));
                    painter.add(egui::Shape::line(
                        arc_points(center, radius, f),
                        egui::Stroke::new(DONUT_STROKE, theme::usage_color(f)),
                    ));
                }
            }
        }
    }
    resp.on_hover_text(context_text(u, working));
}

pub(crate) fn fmt_tokens(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

fn context_text(u: &UsageTotals, working: bool) -> String {
    let t = &crate::i18n::t().chat;
    let base = if u.context_window_max == 0 {
        if u.context_tokens_used == 0 {
            t.meters_ctx_empty.to_string()
        } else {
            (t.meters_ctx_unknown)(&fmt_tokens(u.context_tokens_used))
        }
    } else {
        let pct = u.context_tokens_used as f64 / u.context_window_max as f64 * 100.0;
        (t.meters_ctx_usage)(
            &fmt_tokens(u.context_tokens_used),
            &fmt_tokens(u.context_window_max),
            pct,
        )
    };
    if working {
        (t.meters_updating)(&base)
    } else {
        base
    }
}

fn usage_text(u: &UsageTotals) -> String {
    breakdown(u.input_tokens, u.output_tokens, u.cache_read_tokens)
}

/// "in X · out Y · cache Z", the wording of the session's usage tooltip.
pub(crate) fn breakdown(input: u64, output: u64, cache: u64) -> String {
    (crate::i18n::t().chat.meters_usage)(
        &fmt_tokens(input),
        &fmt_tokens(output),
        &fmt_tokens(cache),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn context_fraction_is_none_without_a_window_and_capped_at_one() {
        let mut u = UsageTotals {
            context_tokens_used: 500,
            ..Default::default()
        };
        assert_eq!(context_fraction(&u), None);
        u.context_window_max = 1000;
        assert_eq!(context_fraction(&u), Some(0.5));
        u.context_tokens_used = 5000;
        assert_eq!(context_fraction(&u), Some(1.0));
        assert_eq!(theme::usage_color(0.0), theme::ok(), "empty is green");
        assert_eq!(theme::usage_color(1.0), theme::danger(), "full is red");
    }

    #[test]
    fn the_arc_starts_at_the_top_and_goes_clockwise() {
        let c = egui::pos2(10.0, 10.0);
        let quarter = arc_points(c, 5.0, 0.25);
        let (first, last) = (quarter[0], *quarter.last().unwrap());
        assert!((first - egui::pos2(10.0, 5.0)).length() < 0.01, "{first:?}");
        assert!((last - egui::pos2(15.0, 10.0)).length() < 0.01, "{last:?}");
    }

    #[test]
    fn meters_format_compactly() {
        assert_eq!(fmt_tokens(999), "999");
        assert_eq!(fmt_tokens(12_345), "12.3k");
        assert_eq!(fmt_tokens(2_500_000), "2.5M");
        let u = UsageTotals {
            context_tokens_used: 50_000,
            context_window_max: 200_000,
            input_tokens: 1_200,
            output_tokens: 300,
            cache_read_tokens: 5_000,
            cost_usd: 0.1234,
        };
        assert_eq!(context_text(&u, false), "ctx 50.0k / 200.0k (25%)");
        assert_eq!(
            context_text(&u, true),
            "ctx 50.0k / 200.0k (25%) \u{b7} updating when turn completes"
        );
        assert_eq!(usage_text(&u), "in 1.2k · out 300 · cache 5.0k");
        assert_eq!(context_text(&UsageTotals::default(), false), "ctx —");
        assert_eq!(
            context_text(&UsageTotals::default(), true),
            "ctx — \u{b7} updating when turn completes"
        );
        let imported = UsageTotals {
            context_tokens_used: 42_000,
            ..UsageTotals::default()
        };
        assert_eq!(context_text(&imported, false), "ctx 42.0k / ?");
    }

    #[test]
    fn context_donut_requests_frames_only_while_working() {
        let delay = |working: bool| {
            let ctx = egui::Context::default();
            let u = UsageTotals {
                context_tokens_used: 50_000,
                context_window_max: 200_000,
                ..Default::default()
            };
            let mut out = None;
            for _ in 0..3 {
                let full = ctx.run_ui(egui::RawInput::default(), |ui| {
                    session_stats(ui, &u, working);
                });
                out = full
                    .viewport_output
                    .get(&egui::ViewportId::ROOT)
                    .map(|v| v.repaint_delay);
                full.drop_without_applying_deltas();
            }
            out
        };
        assert!(delay(true).is_some_and(|d| d <= SPIN_FRAME));
        assert!(delay(false).is_some_and(|d| d > SPIN_FRAME));
    }

    #[test]
    fn donut_shapes_share_the_same_middle_stroke_radius() {
        let c = egui::pos2(10.0, 10.0);
        let r = (DONUT_SIZE - DONUT_STROKE) / 2.0;
        let pts = circle_points(c, r);
        assert_eq!(pts.len(), 64);
        assert!(pts.iter().all(|p| ((*p - c).length() - r).abs() < 0.01));
        assert!((*pts.first().unwrap() - *pts.last().unwrap()).length() > 0.1);

        let inspect = |u: UsageTotals, working: bool| {
            let ctx = egui::Context::default();
            let full = ctx.run_ui(egui::RawInput::default(), |ui| {
                session_stats(ui, &u, working);
            });
            let mut paths = Vec::new();
            for clipped in &full.shapes {
                match &clipped.shape {
                    egui::Shape::Circle(_) => panic!("circle_stroke strokes outside the radius"),
                    egui::Shape::Path(p) => paths.push(p.clone()),
                    _ => {}
                }
            }
            full.drop_without_applying_deltas();
            paths
        };

        // Idle empty and idle sub-0.5% draw a single closed track ring (no vertical sliver).
        let empty = inspect(UsageTotals::default(), false);
        assert_eq!(empty.len(), 1);
        assert!(empty[0].closed);

        let tiny = inspect(
            UsageTotals {
                context_tokens_used: 2_000,
                context_window_max: 1_000_000,
                ..Default::default()
            },
            false,
        );
        assert_eq!(tiny.len(), 1);
        assert!(tiny[0].closed);

        // Working draws two open disjoint arcs of identical width on the same radius.
        let busy = inspect(
            UsageTotals {
                context_tokens_used: 15_000,
                context_window_max: 1_000_000,
                ..Default::default()
            },
            true,
        );
        assert_eq!(busy.len(), 2);
        assert!(busy
            .iter()
            .all(|p| !p.closed && p.stroke.width == DONUT_STROKE));
    }
}
