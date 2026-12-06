//! The provider quota meters in the top bar.

use super::*;

/// A provider's glyph is its symbol and one pair of bars per model group; with several groups the
/// pairs are narrower so the glyph stays small. Gaps: symbol to bars, between pairs, after it.
pub(super) const QUOTA_SYMBOL: f32 = 16.0;

pub(super) const QUOTA_PAIR_GAP: f32 = 4.0;

pub(super) const QUOTA_SLOT_GAP: f32 = 8.0;

pub(super) fn quota_pair_width(pairs: usize) -> f32 {
    if pairs <= 1 {
        48.0
    } else {
        28.0
    }
}

/// The glyph's own width for `groups` model groups (an empty one still draws a pair).
pub(super) fn quota_glyph_width(groups: usize) -> f32 {
    let n = groups.max(1);
    QUOTA_SYMBOL + 8.0 + n as f32 * quota_pair_width(n) + (n - 1) as f32 * QUOTA_PAIR_GAP
}

/// The glyph plus the gap after it.
pub(super) fn quota_slot_width(groups: usize) -> f32 {
    quota_glyph_width(groups) + QUOTA_SLOT_GAP
}

/// How many glyphs, in order, fit in `room` once the centered toggle has its space.
pub(super) fn quota_groups_that_fit(room: f32, toggle: f32, widths: &[f32]) -> usize {
    let mut free = room - toggle - 24.0;
    let mut n = 0;
    for w in widths {
        if free < *w {
            break;
        }
        free -= w;
        n += 1;
    }
    n
}

/// Everything known about one provider's quota: the windows its events reported (one unnamed
/// group) and the named groups it answered on request.
pub(super) fn quota_groups(app: &App, provider: ProviderId) -> Vec<QuotaGroup> {
    let mut out = Vec::new();
    let events: Vec<QuotaWindow> = app
        .quota
        .iter()
        .filter(|(p, _)| *p == provider)
        .map(|(_, w)| w.clone())
        .collect();
    if !events.is_empty() {
        out.push(QuotaGroup {
            name: String::new(),
            windows: events,
        });
    }
    out.extend(
        app.provider_quota
            .get(&provider)
            .cloned()
            .unwrap_or_default(),
    );
    out
}

/// External web dashboard for providers whose CLI does not report quota windows.
pub(super) fn quota_url(provider: ProviderId) -> Option<&'static str> {
    match provider {
        ProviderId::OpenCode => Some("https://opencode.ai/console"),
        ProviderId::Claude
        | ProviderId::Antigravity
        | ProviderId::Codex
        | ProviderId::Grok
        | ProviderId::Copilot
        | ProviderId::Local => None,
    }
}

/// A provider's quota as a glyph: its symbol, then per model group a 5 px bar for the session
/// window over a hairline for the weekly one; the numbers are in the tooltip, in the same order.
/// For providers that only show quota on a web dashboard (OpenCode), the bars stay for visual
/// consistency with an external-link label over them, and clicking opens the dashboard.
pub(super) fn quota_group(
    ui: &mut egui::Ui,
    provider: ProviderId,
    name: &str,
    groups: &[QuotaGroup],
) {
    let t = &crate::i18n::t().windows;
    let now = OffsetDateTime::now_utc();
    let height = ui.available_height();
    let url = groups.is_empty().then(|| quota_url(provider)).flatten();
    let sense = if url.is_some() {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, mut resp) =
        ui.allocate_exact_size(egui::vec2(quota_glyph_width(groups.len()), height), sense);
    if url.is_some() {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    let mid = rect.center().y;
    if let Some(tex) = crate::chat::conversation::company_symbol(ui.ctx(), provider) {
        let r = egui::Rect::from_center_size(
            egui::pos2(rect.left() + QUOTA_SYMBOL / 2.0, mid),
            egui::vec2(QUOTA_SYMBOL, QUOTA_SYMBOL),
        );
        painter.image(
            tex.id(),
            r,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            crate::chat::conversation::company_symbol_tint(provider),
        );
    }
    let pairs = groups.len().max(1);
    let width = quota_pair_width(pairs);
    let bars_left = rect.left() + QUOTA_SYMBOL + 8.0;
    for i in 0..pairs {
        let left = bars_left + i as f32 * (width + QUOTA_PAIR_GAP);
        let bar = |y: f32, h: f32, kind: QuotaKind| {
            let fraction = groups
                .get(i)
                .and_then(|g| g.windows.iter().find(|q| q.kind == kind))
                .map_or(0.0, |q| (quota_pct(q, now) / 100.0).clamp(0.0, 1.0));
            let track =
                egui::Rect::from_min_size(egui::pos2(left, y - h / 2.0), egui::vec2(width, h));
            painter.rect_filled(track, 0.0, theme::border());
            let mut fill = track;
            fill.set_width(track.width() * fraction);
            painter.rect_filled(fill, 0.0, theme::usage_color(fraction));
        };
        bar(mid - 4.0, 5.0, QuotaKind::FiveHour);
        bar(mid + 3.0, 2.0, QuotaKind::SevenDay);
    }
    if let Some(url) = url {
        let color = if resp.hovered() {
            theme::accent()
        } else {
            theme::text_muted()
        };
        painter.text(
            egui::pos2(bars_left + width / 2.0, mid - 1.0),
            egui::Align2::CENTER_CENTER,
            format!("{} {}", t.quota_web, icons::EXTERNAL_LINK),
            egui::FontId::proportional(10.0),
            color,
        );
        if resp.clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }
    resp.on_hover_ui(|ui| {
        ui.label(RichText::new(name).strong());
        if groups.is_empty() {
            if let Some(url) = url {
                ui.label(t.quota_not_reported);
                let host = url.strip_prefix("https://").unwrap_or(url);
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        (t.quota_open_url)(host),
                        icons::EXTERNAL_LINK
                    ))
                    .color(theme::accent()),
                );
            } else {
                ui.label(t.quota_no_data_yet);
            }
        }
        for g in groups {
            if !g.name.is_empty() {
                ui.label(RichText::new(&g.name).color(theme::text_muted()));
            }
            for kind in [QuotaKind::FiveHour, QuotaKind::SevenDay] {
                let label = match kind {
                    QuotaKind::FiveHour => t.quota_five_hour,
                    QuotaKind::SevenDay => t.quota_weekly,
                };
                ui.label(match g.windows.iter().find(|q| q.kind == kind) {
                    Some(q) => {
                        let used = (t.quota_used)(label, quota_pct(q, now));
                        match reset_text(q, now) {
                            Some(r) => format!("{used} \u{b7} {}", r.to_lowercase()),
                            None => used,
                        }
                    }
                    None => (t.quota_no_data)(label),
                });
            }
        }
    });
}

/// A window whose reset time has passed holds no usage any more.
pub(super) fn quota_pct(q: &QuotaWindow, now: OffsetDateTime) -> f32 {
    if q.resets_at.is_some_and(|at| at <= now) {
        0.0
    } else {
        q.utilization_pct
    }
}

/// Nothing once the window has ended: no session has started a new one, so there is no reset to
/// count down to.
pub(super) fn reset_text(q: &QuotaWindow, now: OffsetDateTime) -> Option<String> {
    let at = q.resets_at.filter(|at| *at > now)?;
    Some((crate::i18n::t().windows.quota_resets_in)(&duration_text(
        (at - now).whole_seconds(),
    )))
}

pub(super) fn duration_text(secs: i64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    match (d, h) {
        (0, 0) => format!("{m}m"),
        (0, _) => format!("{h}h {m}m"),
        _ => format!("{d}d {h}h"),
    }
}
