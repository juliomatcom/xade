//! The banner under the stats row: the model's summary of the change with its overall risk, the
//! actions that carry it elsewhere, and a note when part of the triage failed.

use egui::{vec2, Align, Layout, Rect, RichText, Sense, Ui, UiBuilder};

use super::state::{Focus, PrReviewerState};
use super::treemap_view::{risk_color, risk_word};
use super::{ai_ui, Opts, ViewAction};
use crate::i18n;
use crate::settings::theme;
use crate::ui::splitter::{self, Axis, Drag};
use crate::ui::{controls, icons};
use crate::workspace::pr_reviewer::ai::{self, FileVerdict, Finding, Summary, TestsStatus};
use crate::workspace::pr_reviewer::Risk;

/// How long "Copied" replaces the Copy button's label, in seconds.
const COPIED_FOR: f64 = 1.5;
/// The least the banner can be dragged to, and the room it leaves the map below.
const MIN_BANNER: f32 = 44.0;
const MIN_BELOW: f32 = 160.0;
/// The banner's inner margin, and its height until its content has been measured.
const MARGIN: egui::Vec2 = vec2(10.0, 6.0);
const FIRST_H: f32 = 90.0;

pub fn show(ui: &mut Ui, state: &mut PrReviewerState, opts: &Opts) -> Option<ViewAction> {
    let findings = all_findings(state);
    let line_id = ui.make_persistent_id("pr_banner_line");
    if state.summary.is_none() && state.ai.triage_failed.is_none() && findings.is_empty() {
        ui.data_mut(|d| d.insert_temp(line_id, None::<(Rect, f32, f32)>));
        return None;
    }
    let t = &i18n::t().windows;
    let now = ui.input(|i| i.time);
    let copied = now < state.ai.copied_until;
    let summary = state.summary.clone();
    let failed = state.ai.triage_failed.clone();
    let (mut action, mut copy) = (None, false);
    let mut picked: Option<(String, Option<usize>)> = None;
    // As tall as its content unless the user dragged its bottom border; it scrolls when shorter.
    let content_id = ui.make_persistent_id("pr_banner_content");
    let content: Option<f32> = ui.data(|d| d.get_temp(content_id));
    let max_h = (ui.available_height() - MIN_BELOW).max(MIN_BANNER);
    let height = splitter::fit(
        state.banner_h,
        content.unwrap_or(FIRST_H),
        max_h,
        MIN_BANNER,
        0.0,
    );
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::bg_window());
    let mut inner = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(MARGIN))
            .layout(Layout::top_down(Align::Min)),
    );
    inner.set_clip_rect(rect.intersect(ui.clip_rect()));
    let scrolled = egui::ScrollArea::vertical()
        .id_salt("pr_banner")
        .auto_shrink([false, false])
        .show(&mut inner, |ui| {
            ui.set_width(ui.available_width());
            if let Some(s) = &summary {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if let Some(chat) = opts.chat_target {
                        let ask = ui
                            .add(egui::Button::new(t.pr_ai_ask_chat))
                            .on_hover_text((t.pr_ai_ask_in)(chat));
                        if ask.clicked() {
                            action = Some(ViewAction::AskInChat(chat_prompt(state)));
                        }
                    }
                    // The copy icon, whose name shows on hover; a check says it worked.
                    let (glyph, tip) = if copied {
                        (icons::APPROVE, t.pr_ai_copied)
                    } else {
                        (icons::COPY, t.pr_ai_copy_md)
                    };
                    let side = ui.spacing().interact_size.y;
                    let btn = ui.add(egui::Button::new("").min_size(vec2(side, side)));
                    let size = egui::TextStyle::Button.resolve(ui.style()).size;
                    controls::paint_centered_glyph(ui, btn.rect, glyph, size, theme::text());
                    btn.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
                    copy = btn.on_hover_text(tip).clicked();
                    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                        controls::badge(
                            ui,
                            &(t.pr_tip_risk)(risk_word(s.overall)),
                            risk_color(s.overall),
                        );
                        ui.add(egui::Label::new(&s.text).wrap())
                            .on_hover_text(t.pr_ai_not_sure);
                    });
                });
            }
            if let Some((n, total, why)) = &failed {
                ui.add(
                    egui::Label::new(
                        RichText::new((t.pr_ai_triage_failed)(*n, *total, why))
                            .small()
                            .color(theme::warn()),
                    )
                    .wrap(),
                );
            }
            if !findings.is_empty() {
                ui.add_space(4.0);
                let page = ai_ui::pager(
                    ui,
                    ui.make_persistent_id("pr_all_findings_page"),
                    findings.len(),
                    &(t.pr_findings_title)(findings.len()),
                );
                for (path, f) in &findings[page] {
                    if finding_line(ui, path, f) {
                        picked = Some((path.clone(), f.line));
                    }
                }
            }
        });
    let content_h = scrolled.content_size.y + 2.0 * MARGIN.y;
    if content != Some(content_h) {
        ui.data_mut(|d| d.insert_temp(content_id, content_h));
        ui.ctx().request_repaint();
    }
    // The bottom border is the divider, drawn by `divider` once the map below is.
    let line = Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - 0.5),
        egui::pos2(rect.right(), rect.bottom() - 0.5),
    );
    ui.data_mut(|d| d.insert_temp(line_id, Some((line, rect.top(), max_h))));
    if let Some((path, line)) = picked {
        state.focus = line.map(|line| Focus {
            path: path.clone(),
            line,
            scroll: true,
        });
        state.selected = Some(path);
    }
    if copy {
        ui.ctx().copy_text(markdown(state));
        state.ai.copied_until = now + COPIED_FOR;
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(COPIED_FOR));
    }
    action
}

/// The banner's bottom border, as a divider: drags its height, double click resets it. Drawn after
/// everything below the banner, so it is above it and grabbable on both sides of the line.
pub fn divider(ui: &mut Ui, state: &mut PrReviewerState) {
    let id = ui.make_persistent_id("pr_banner_line");
    let Some((line, top, max_h)) = ui
        .data(|d| d.get_temp::<Option<(Rect, f32, f32)>>(id))
        .flatten()
    else {
        return;
    };
    match splitter::divider(ui, id.with("split"), line, Axis::Horizontal) {
        Drag::To(y) => {
            state.banner_h = Some(splitter::fit(Some(y - top), 0.0, max_h, MIN_BANNER, 0.0));
        }
        Drag::Reset => state.banner_h = None,
        Drag::None => {}
    }
}

/// Every finding of the model, the worst first; the ones of a riskier file first among equals.
pub fn all_findings(state: &PrReviewerState) -> Vec<(String, Finding)> {
    let Some(review) = &state.review else {
        return Vec::new();
    };
    let verdicts: Vec<FileVerdict> = state.verdicts.values().cloned().collect();
    let mut out = Vec::new();
    for path in ai::review_order(review, &verdicts) {
        if let Some(v) = state.verdicts.get(&path) {
            out.extend(v.findings.iter().map(|f| (path.clone(), f.clone())));
        }
    }
    // Stable: the order of the files is kept within a severity.
    out.sort_by_key(|(_, f)| f.severity);
    out
}

/// One finding of the banner: severity, where, and what; true when it was clicked.
fn finding_line(ui: &mut Ui, path: &str, f: &Finding) -> bool {
    let color = ai_ui::severity_color(f.severity);
    let at = f.line.map(|l| format!(":{l}")).unwrap_or_default();
    let row = ui.horizontal(|ui| {
        let (chip, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter().rect_filled(chip, 0.0, color);
        ui.label(
            RichText::new(format!("{path}{at}"))
                .small()
                .monospace()
                .color(theme::text_muted()),
        );
        ui.add(egui::Label::new(&f.text).truncate());
    });
    let resp = ui
        .interact(
            row.response.rect,
            ui.make_persistent_id(("pr_banner_finding", path, &f.text)),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(ai_ui::severity_word(f.severity));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &f.text));
    if resp.hovered() {
        ui.painter()
            .rect_filled(row.response.rect, 0.0, theme::text().gamma_multiply(0.06));
    }
    resp.clicked()
}

/// The reviewed files the model rates at least `min`, riskiest first, with their verdicts.
fn flagged(state: &PrReviewerState, min: Risk) -> Vec<(String, Risk, &FileVerdict)> {
    let Some(review) = &state.review else {
        return Vec::new();
    };
    let verdicts: Vec<FileVerdict> = state.verdicts.values().cloned().collect();
    ai::review_order(review, &verdicts)
        .into_iter()
        .filter_map(|p| {
            let file = review.file(&p)?;
            let v = state.verdicts.get(&p)?;
            let risk = ai::effective_risk(file, Some(v));
            (risk >= min).then_some((p, risk, v))
        })
        .collect()
}

fn tests_word(tests: TestsStatus) -> &'static str {
    let t = &i18n::t().windows;
    match tests {
        TestsStatus::Covered => t.pr_tests_covered,
        TestsStatus::Partial => t.pr_tests_partial,
        TestsStatus::None => t.pr_tests_none,
        TestsStatus::NotApplicable => t.pr_tests_na,
    }
}

pub fn tests_line(tests: TestsStatus) -> String {
    (i18n::t().windows.pr_tests)(tests_word(tests))
}

/// The summary and every Medium or High file with its why, tests and findings, as Markdown.
pub fn markdown(state: &PrReviewerState) -> String {
    use std::fmt::Write as _;
    let t = &i18n::t().windows;
    let mut out = format!("## {}\n\n", t.pr_md_title);
    if let Some(Summary { text, overall, .. }) = &state.summary {
        let _ = write!(
            out,
            "{text}\n\n{}\n",
            (t.pr_md_overall)(risk_word(*overall))
        );
    }
    for (path, risk, v) in flagged(state, Risk::Medium) {
        let _ = write!(out, "\n### `{path}` ({})\n", risk_word(risk));
        if !v.why.is_empty() {
            let _ = writeln!(out, "{}", v.why);
        }
        if let Some(tests) = v.tests {
            let _ = writeln!(out, "{}", tests_line(tests));
        }
        for f in &v.findings {
            let at = f.line.map(|l| (t.pr_at_line)(l)).unwrap_or_default();
            let _ = writeln!(
                out,
                "- {}{at}: {}",
                ai_ui::severity_word(f.severity),
                f.text
            );
        }
    }
    out
}

/// What `Ask in chat` puts in the message box: the summary and the files rated High.
pub fn chat_prompt(state: &PrReviewerState) -> String {
    let t = &i18n::t().windows;
    let summary = state
        .summary
        .as_ref()
        .map(|s| {
            s.text
                .lines()
                .map(|l| format!("> {l}"))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let files: Vec<String> = flagged(state, Risk::High)
        .into_iter()
        .map(|(path, _, v)| {
            if v.why.is_empty() {
                format!("- {path}")
            } else {
                format!("- {path}: {}", v.why)
            }
        })
        .collect();
    let files = if files.is_empty() {
        t.pr_md_none.to_string()
    } else {
        files.join("\n")
    };
    (t.pr_chat_prompt)(&summary, &files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::pr_reviewer::ai::{Finding, Severity};
    use crate::workspace::pr_reviewer::source::DiffSource;
    use crate::workspace::pr_reviewer::{ChangeStatus, CompareSpec, FileRole, Review, ReviewFile};

    fn file(path: &str, lines: usize, risk: Risk) -> ReviewFile {
        ReviewFile {
            path: path.into(),
            from: None,
            status: ChangeStatus::Modified,
            added: lines,
            removed: 0,
            role: FileRole::Source,
            risk,
            reasons: Vec::new(),
        }
    }

    fn verdict(path: &str, risk: Risk, why: &str, findings: Vec<Finding>) -> FileVerdict {
        FileVerdict {
            path: path.into(),
            risk,
            why: why.into(),
            tests: Some(TestsStatus::Partial),
            findings,
        }
    }

    fn state() -> PrReviewerState {
        let mut s = PrReviewerState::default();
        let gen = s.start(&CompareSpec::WorkingTree);
        let review = Review {
            repo_root: "/r".into(),
            analyzed_dir: "/r".into(),
            source_label: String::new(),
            pr_state: None,
            pr_url: String::new(),
            pr_approved: None,
            context: String::new(),
            files: vec![
                file("a.rs", 5, Risk::Low),
                file("b.rs", 50, Risk::Low),
                file("c.rs", 9, Risk::Low),
            ],
            hidden: Vec::new(),
            diffs: DiffSource::default(),
        };
        s.finish(gen, Ok(review));
        s.verdicts.insert(
            "a.rs".into(),
            verdict("a.rs", Risk::Low, "Just a rename.", Vec::new()),
        );
        s.verdicts.insert(
            "b.rs".into(),
            verdict(
                "b.rs",
                Risk::High,
                "Drops the auth check.",
                vec![Finding {
                    line: Some(42),
                    severity: Severity::Critical,
                    text: "Anyone can call this.".into(),
                }],
            ),
        );
        s.verdicts.insert(
            "c.rs".into(),
            verdict("c.rs", Risk::Medium, "New retry loop.", Vec::new()),
        );
        s.summary = Some(Summary {
            text: "Moves the auth check.\nCould break logins.".into(),
            overall: Risk::High,
            order: Vec::new(),
        });
        s
    }

    #[test]
    fn all_findings_list_the_worst_first_and_the_riskier_file_first_among_equals() {
        let mut s = state();
        let f = |severity, text: &str| Finding {
            line: None,
            severity,
            text: text.into(),
        };
        s.verdicts.get_mut("c.rs").unwrap().findings = vec![
            f(Severity::Minor, "c minor"),
            f(Severity::Critical, "c critical"),
        ];
        s.verdicts
            .get_mut("b.rs")
            .unwrap()
            .findings
            .push(f(Severity::Minor, "b minor"));
        let order: Vec<String> = all_findings(&s).into_iter().map(|(_, f)| f.text).collect();
        // b is rated High, c Medium: b's critical, then c's, then b's minor before c's.
        assert_eq!(
            order,
            ["Anyone can call this.", "c critical", "b minor", "c minor"]
        );
        assert!(all_findings(&PrReviewerState::default()).is_empty());
    }

    #[test]
    fn the_markdown_has_the_summary_and_only_medium_and_high_files_riskiest_first() {
        let md = markdown(&state());
        assert!(
            md.starts_with("## Review summary\n\nMoves the auth check."),
            "{md}"
        );
        assert!(md.contains("Overall risk: high"));
        let (b, c) = (md.find("### `b.rs` (high)"), md.find("### `c.rs` (medium)"));
        assert!(b.is_some() && c.is_some() && b < c, "{md}");
        assert!(!md.contains("a.rs"), "a low file is left out");
        assert!(md.contains("Drops the auth check.\nTests: partial\n"));
        assert!(md.contains("- critical (line 42): Anyone can call this."));
    }

    #[test]
    fn the_chat_prompt_quotes_the_summary_and_lists_the_high_files() {
        let p = chat_prompt(&state());
        assert!(
            p.contains("> Moves the auth check.\n> Could break logins."),
            "{p}"
        );
        assert!(p.contains("- b.rs: Drops the auth check."));
        assert!(!p.contains("c.rs"), "medium files are not in it");
        let mut none = state();
        none.verdicts.remove("b.rs");
        assert!(chat_prompt(&none).contains(i18n::t().windows.pr_md_none));
    }
}
