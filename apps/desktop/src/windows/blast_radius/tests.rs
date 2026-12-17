use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::*;
use crate::workspace::blast_radius::layout::{Column, LayoutKey};
use crate::workspace::blast_radius::{BlastEdge, NodeRole, RefConfidence, SymbolNode, Verdict};
use crate::workspace::diff::model::DiffData;

fn id(path: &str, symbol: &str, line: usize) -> NodeId {
    NodeId {
        path: path.into(),
        symbol: symbol.into(),
        start_line: line,
    }
}

fn node(
    path: &str,
    symbol: &str,
    line: usize,
    role: NodeRole,
    change: Option<ChangeKind>,
) -> SymbolNode {
    SymbolNode {
        id: id(path, symbol, line),
        role,
        change,
        end_line: line + 4,
        added: 3,
        removed: 1,
        is_test: role == NodeRole::Test,
        confidence: (role != NodeRole::Modified).then_some(RefConfidence::Qualified),
        snippet: (role != NodeRole::Modified).then(|| format!("{symbol}(1)")),
    }
}

fn edge(from: &SymbolNode, to: &SymbolNode, line: usize) -> BlastEdge {
    BlastEdge {
        from: from.id.clone(),
        to: to.id.clone(),
        confidence: RefConfidence::Qualified,
        call_line: Some(line),
        call_snippet: Some(format!("call at {line}")),
    }
}

/// `f` (signature) and `g` (body) in a.rs, `h` (deleted) in b.rs; callers in r.rs, a test.
fn graph() -> BlastGraph {
    let m = NodeRole::Modified;
    let f = node("a.rs", "f", 1, m, Some(ChangeKind::Signature));
    let g = node("a.rs", "g", 10, m, Some(ChangeKind::Body));
    let h = node("b.rs", "h", 3, m, Some(ChangeKind::Deleted));
    let caller = node("r.rs", "caller", 4, NodeRole::Reference, None);
    let test = node("t.rs", "test_f", 2, NodeRole::Test, None);
    let edges = vec![
        edge(&caller, &f, 5),
        edge(&caller, &h, 6),
        edge(&test, &f, 3),
    ];
    let old = "fn f() {}\n\nfn g() {\n    1\n}\n";
    let new = "fn f(a: u8) {}\n\nfn g() {\n    2\n}\n";
    let diff = DiffData::from_texts(Path::new("/r/a.rs"), old, new);
    BlastGraph {
        repo_root: PathBuf::from("/r"),
        analyzed_dir: PathBuf::from("/r"),
        source_label: String::new(),
        nodes: [f, g, h, caller, test]
            .into_iter()
            .map(|n| (n.id.clone(), n))
            .collect(),
        edges,
        file_diffs: BTreeMap::from([("a.rs".to_string(), diff)]),
        verdict: Verdict {
            modified_count: 3,
            signature_breaks: 1,
            deleted_with_refs: 1,
            deleted_live_refs: 1,
            reference_count: 1,
            reference_files: 1,
            untested_count: 2,
            collapsed_noise_files: 2,
            total_diff_lines: 10,
        },
        auto_collapsed: false,
    }
}

fn loaded() -> BlastRadiusState {
    let mut s = BlastRadiusState::default();
    s.set_graph(graph());
    s.ensure_layout();
    s
}

fn sym(s: &BlastRadiusState, name: &str) -> LayoutKey {
    s.layout
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|n| matches!(&n.key, LayoutKey::Symbol(id) if id.symbol == name))
        .unwrap()
        .key
        .clone()
}

#[test]
fn a_stale_result_is_dropped() {
    let mut s = BlastRadiusState::default();
    let first = s.start();
    let second = s.start();
    assert!(s.loading && second == first + 1);
    assert!(!s.finish(first, Ok(graph())));
    assert!(s.graph.is_none() && s.loading);
    assert!(s.finish(second, Ok(graph())));
    assert!(!s.loading && s.graph.is_some());
    let third = s.start();
    assert!(s.finish(third, Err(BlastError::NotARepo)));
    assert!(s.graph.is_none() && s.layout.is_none());
    assert_eq!(s.error, Some(BlastError::NotARepo));
}

#[test]
fn tab_cycles_through_the_modified_plates_and_wraps() {
    let mut s = loaded();
    // Top to bottom: `h`'s file has a live reference, so it comes first.
    let order: Vec<String> = s
        .modified_keys()
        .into_iter()
        .map(|k| match k {
            LayoutKey::Symbol(id) => id.symbol,
            LayoutKey::FileGroup(p) => p,
        })
        .collect();
    assert_eq!(order, ["h", "f", "g"]);
    assert!(s.selection.is_none());
    s.cycle(true);
    assert_eq!(s.selection, Some(Selection::Node(sym(&s, "h"))));
    s.cycle(true);
    s.cycle(true);
    assert_eq!(s.selection, Some(Selection::Node(sym(&s, "g"))));
    s.cycle(true);
    assert_eq!(s.selection, Some(Selection::Node(sym(&s, "h"))));
    s.cycle(false);
    assert_eq!(s.selection, Some(Selection::Node(sym(&s, "g"))));
    // From nothing, back goes to the last plate.
    s.selection = None;
    s.cycle(false);
    assert_eq!(s.selection, Some(Selection::Node(sym(&s, "g"))));
    // A selected reference starts the cycle over.
    s.selection = Some(Selection::Node(sym(&s, "caller")));
    s.cycle(true);
    assert_eq!(s.selection, Some(Selection::Node(sym(&s, "h"))));
}

/// The canvas takes the layout out of the state while it draws, so Tab cycles over the one it holds.
#[test]
fn tab_cycles_over_a_layout_taken_out_of_the_state() {
    let mut s = loaded();
    let layout = s.layout.take().unwrap();
    assert!(s.cycle(true).is_none(), "the state alone has no plates");
    let key = s.cycle_in(&layout, true).unwrap();
    assert_eq!(s.selection, Some(Selection::Node(key)));
}

#[test]
fn a_verdict_count_toggles_its_filter() {
    let mut s = loaded();
    s.toggle_verdict(VerdictFilter::SignatureBreaks);
    assert_eq!(s.filter.verdict, VerdictFilter::SignatureBreaks);
    s.ensure_layout();
    assert!(s.layout.as_ref().unwrap().nodes.iter().all(|n| matches!(
        &n.key, LayoutKey::Symbol(id) if ["f", "caller", "test_f"].contains(&id.symbol.as_str())
    )));
    s.toggle_verdict(VerdictFilter::Untested);
    assert_eq!(s.filter.verdict, VerdictFilter::Untested);
    s.toggle_verdict(VerdictFilter::Untested);
    assert_eq!(s.filter.verdict, VerdictFilter::All);
    s.ensure_layout();
    assert_eq!(s.layout.as_ref().unwrap().nodes.len(), 5);
}

#[test]
fn the_layout_is_recomputed_only_when_the_filter_changes() {
    let mut s = loaded();
    s.selection = Some(Selection::Node(sym(&s, "f")));
    let before = s.layout.clone().unwrap();
    s.ensure_layout();
    assert_eq!(s.layout.as_ref().unwrap(), &before);
    assert!(s.selection.is_some());
    // A selection that the filter hides is dropped.
    s.filter.hide_tests = true;
    s.selection = Some(Selection::Node(sym(&s, "test_f")));
    s.ensure_layout();
    assert!(s.selection.is_none());
    assert_eq!(s.layout.as_ref().unwrap().nodes.len(), 4);
}

#[test]
fn selecting_a_folded_symbol_opens_its_file() {
    let mut s = loaded();
    s.filter.collapsed_files.insert("a.rs".into());
    s.ensure_layout();
    assert!(s
        .layout
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .any(|n| n.key == LayoutKey::FileGroup("a.rs".into())));
    s.select_symbol(&id("a.rs", "f", 1));
    s.ensure_layout();
    assert!(!s.filter.collapsed_files.contains("a.rs"));
    assert_eq!(s.selection, Some(Selection::Node(sym(&s, "f"))));
}

#[test]
fn zooming_keeps_the_point_under_the_pointer_and_stays_in_range() {
    let mut s = loaded();
    s.pan = vec2(30.0, 10.0);
    let anchor = vec2(200.0, 120.0);
    let content = (anchor - s.pan) / s.zoom;
    s.zoom_at(anchor, 1.5);
    assert_eq!(s.zoom, 1.5);
    let after = (anchor - s.pan) / s.zoom;
    assert!((after - content).length() < 1e-3);
    s.zoom_at(anchor, 100.0);
    assert_eq!(s.zoom, MAX_ZOOM);
    s.zoom_at(anchor, 0.0001);
    assert_eq!(s.zoom, MIN_ZOOM);
    // Fit frames the whole schematic, never bigger than life.
    let b = s.layout.as_ref().unwrap().bounds.size();
    s.fit_bounds(b, b * 4.0);
    assert_eq!(s.zoom, 1.0);
    s.fit_bounds(b, b * 0.5);
    assert_eq!(s.zoom, 0.5);
    s.fit_bounds(b, b * 0.01);
    assert_eq!(s.zoom, MIN_ZOOM);
}

#[test]
fn the_source_bar_builds_a_compare_spec_once_complete() {
    let mut s = BlastRadiusState::default();
    assert_eq!(s.spec(), Some(CompareSpec::WorkingTree));
    s.mode = SourceMode::Refs;
    assert_eq!(s.spec(), None);
    s.base_ref = " main ".into();
    s.head_ref = "feature".into();
    assert_eq!(
        s.spec(),
        Some(CompareSpec::Refs {
            base: "main".into(),
            head: "feature".into()
        })
    );
    s.mode = SourceMode::GitHubPr;
    assert_eq!(s.spec(), None);
    s.pr_input = " 42 ".into();
    assert_eq!(s.spec(), Some(CompareSpec::GitHubPr("42".into())));
    s.mode = SourceMode::Turn;
    assert_eq!(s.spec(), None);
}

#[test]
fn ask_in_chat_names_the_symbol_and_its_callers() {
    let g = graph();
    assert_eq!(
        ask_prompt(&g, &id("a.rs", "f", 1), None).unwrap(),
        "Review the impact of this change (SIGNATURE CHANGED): @a.rs:1 (f)\nAffected callers:\n- @r.rs:5 (caller)\n- @t.rs:3 (test_f)"
    );
    assert_eq!(
        ask_prompt(&g, &id("a.rs", "g", 10), None).unwrap(),
        "Review the impact of this change (MODIFIED): @a.rs:10 (g)\nNo callers were found."
    );
    assert!(ask_prompt(&g, &id("nope.rs", "x", 1), None).is_none());
}

#[test]
fn every_analysis_error_has_words() {
    for e in [
        BlastError::GitMissing,
        BlastError::NotARepo,
        BlastError::GhMissing,
        BlastError::GhUnauthenticated,
        BlastError::PrNotLocal,
        BlastError::Failed("boom".into()),
    ] {
        assert!(!error_text(&e).is_empty());
    }
    assert!(error_text(&BlastError::GhUnauthenticated).contains("gh auth login"));
    assert!(error_text(&BlastError::Failed("boom".into())).contains("boom"));
}

#[test]
fn a_symbol_diff_holds_only_its_own_lines() {
    let old: String = (1..=30).map(|i| format!("l{i}\n")).collect();
    let new = old.replace("l5\n", "L5\n").replace("l25\n", "L25\n");
    let diff = DiffData::from_texts(Path::new("/r/a.txt"), &old, &new);
    let mut n = node("a.txt", "s", 3, NodeRole::Modified, Some(ChangeKind::Body));
    n.end_line = 8;
    let d = super::inspector::symbol_diff(&diff, &n);
    assert_eq!((d.added, d.removed), (1, 1));
    assert_eq!(d.first_changed_line, 5);
    // The lines of the other symbol are not there.
    assert!(!d.rows.iter().any(|r| matches!(
        r,
        crate::workspace::diff::model::Row::Pair(_, Some(c)) if c.text == "L25"
    )));
    let mut gone = node(
        "a.txt",
        "x",
        24,
        NodeRole::Modified,
        Some(ChangeKind::Deleted),
    );
    gone.end_line = 26;
    assert_eq!(super::inspector::symbol_diff(&diff, &gone).removed, 1);
}

fn run_frames(
    state: &mut BlastRadiusState,
    opts: &ShowOpts,
    frames: usize,
) -> Vec<Option<BlastAction>> {
    let ctx = egui::Context::default();
    (0..frames)
        .map(|_| {
            let mut out = None;
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(1100.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    out = show(ui, state, opts);
                },
            )
            .drop_without_applying_deltas();
            out
        })
        .collect()
}

#[test]
fn the_view_draws_every_state_without_panicking() {
    let opts = ShowOpts {
        ai_providers: Vec::new(),
        show_source_picker: true,
        chat_target_label: Some("session".into()),
        esc_closes: true,
    };
    // Nothing analyzed, loading, failed.
    let mut s = BlastRadiusState::default();
    run_frames(&mut s, &opts, 2);
    s.start();
    run_frames(&mut s, &opts, 2);
    s.finish(s.gen, Err(BlastError::GhUnauthenticated));
    run_frames(&mut s, &opts, 2);
    // A graph: fitted on the first frame, then selections of every kind.
    let mut s = BlastRadiusState::default();
    s.set_graph(graph());
    let acts = run_frames(&mut s, &opts, 3);
    assert!(acts.iter().all(Option::is_none));
    assert!(s.layout.is_some() && s.zoom <= 1.0 && s.zoom >= MIN_ZOOM);
    for name in ["f", "g", "h", "caller", "test_f"] {
        s.selection = Some(Selection::Node(sym(&s, name)));
        run_frames(&mut s, &opts, 2);
    }
    s.selection = Some(Selection::Edge(0));
    run_frames(&mut s, &opts, 2);
    s.selection = None;
    // Filters that hide everything, and a folded file.
    s.filter.query = "zzz".into();
    run_frames(&mut s, &opts, 2);
    s.filter.query.clear();
    s.filter.collapsed_files.insert("a.rs".into());
    run_frames(&mut s, &opts, 2);
    // A tiny zoom takes the detail path.
    s.zoom = MIN_ZOOM;
    run_frames(&mut s, &opts, 2);
}

#[test]
fn unified_body_draws_a_diff_in_one_column() {
    let diff = DiffData::from_texts(
        Path::new("/r/a.rs"),
        "fn a() {\n    1\n}\n",
        "fn a() {\n    2\n    3\n}\n",
    );
    let ctx = egui::Context::default();
    for _ in 0..2 {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            crate::workspace::diff::modal::unified_body_marked(ui, &diff, Some(2), true);
            crate::workspace::diff::modal::unified_body_marked(
                ui,
                &DiffData::default(),
                None,
                false,
            );
        })
        .drop_without_applying_deltas();
    }
}

#[test]
fn the_columns_keep_their_order_on_screen_data() {
    let s = loaded();
    let l = s.layout.as_ref().unwrap();
    let x = |c: Column| l.nodes.iter().find(|n| n.column == c).unwrap().rect.min.x;
    assert!(x(Column::Reference) < x(Column::Modified) && x(Column::Modified) < x(Column::Test));
}

// ---- the AI review overlay ----

use crate::workspace::blast_radius::ai::{
    AiOverlay, CheckItem, Feedback, FeedbackKind, RefNote, RefStatus, Risk, SymbolNote,
};

fn overlay_for(s: &BlastRadiusState, risk: Risk) -> AiOverlay {
    let note = |intent: &str| SymbolNote {
        risk,
        intent: intent.into(),
        feedback: vec![Feedback {
            kind: FeedbackKind::Bug,
            text: "Callers still pass one argument.".into(),
            line: Some(1),
        }],
    };
    AiOverlay {
        graph_fp: s.graph_fp,
        recommendation: Some(crate::workspace::blast_radius::ai::Recommendation::Comment),
        what: "f takes a parameter now.".into(),
        check: vec![CheckItem {
            severity: crate::workspace::blast_radius::ai::Severity::Medium,
            text: "S1: callers pass it".into(),
            node: Some(id("a.rs", "f", 1)),
        }],
        symbols: [
            (id("a.rs", "f", 1), note("Adds a parameter.")),
            (id("b.rs", "h", 3), note("Removes h.")),
        ]
        .into(),
        refs: [(
            id("r.rs", "caller", 4),
            RefNote {
                status: RefStatus::FalsePositive,
                how: "A comment, not a call.".into(),
            },
        )]
        .into(),
        tokens: Some(1200),
    }
}

/// A state with the graph and an AI answer of `risk` for `f` and `h`.
fn reviewed(risk: Risk) -> BlastRadiusState {
    let mut s = BlastRadiusState::default();
    s.set_graph(graph());
    let (gen, fp) = s.start_ai().unwrap();
    assert!(s.ai.running);
    let overlay = overlay_for(&s, risk);
    assert!(s.finish_ai(gen, fp, Ok(overlay)));
    s.ensure_layout();
    s
}

/// Every text the view paints in one frame, after the first frames fitted the schematic and the
/// zoom was set to show detail.
fn painted_texts(state: &mut BlastRadiusState, opts: &ShowOpts) -> Vec<String> {
    run_frames(state, opts, 2);
    state.zoom = 1.0;
    state.pan = egui::Vec2::ZERO;
    let ctx = egui::Context::default();
    let mut texts = Vec::new();
    for _ in 0..2 {
        texts.clear();
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(1100.0, 700.0),
                )),
                ..Default::default()
            },
            |ui| {
                show(ui, state, opts);
            },
        );
        fn walk(s: &egui::Shape, v: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => v.push(t.galley.text().to_string()),
                egui::Shape::Vec(l) => l.iter().for_each(|s| walk(s, v)),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        out.drop_without_applying_deltas();
    }
    texts
}

fn quiet_opts() -> ShowOpts {
    ShowOpts {
        ai_providers: vec![(ProviderId::Claude, "Claude")],
        show_source_picker: false,
        chat_target_label: Some("session".into()),
        esc_closes: true,
    }
}

#[test]
fn a_low_ai_risk_never_hides_the_sig_and_del_tags() {
    let w = &i18n::t().windows;
    for risk in [Risk::Low, Risk::Medium, Risk::High] {
        let mut s = reviewed(risk);
        let texts = painted_texts(&mut s, &quiet_opts());
        for tag in [w.blast_tag_sig, w.blast_tag_del] {
            assert!(
                texts.iter().any(|t| t == tag),
                "{risk:?}: no {tag} in {texts:?}"
            );
        }
    }
}

#[test]
fn the_ai_summary_shows_what_the_change_does_and_its_checks_as_plain_text() {
    let mut s = reviewed(Risk::High);
    let texts = painted_texts(&mut s, &quiet_opts());
    assert!(
        texts.iter().any(|t| t == "f takes a parameter now."),
        "{texts:?}"
    );
    assert!(texts.iter().any(|t| t.contains("S1: callers pass it")));
    assert!(texts.iter().any(|t| t.contains("1200 tokens")));
}

#[test]
fn a_false_positive_stays_on_the_schematic_until_hide_noise_is_on() {
    let mut s = reviewed(Risk::Medium);
    let caller = LayoutKey::Symbol(id("r.rs", "caller", 4));
    let has_caller = |s: &BlastRadiusState| {
        s.layout
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .any(|n| n.key == caller)
    };
    assert!(s.filter.noise.contains(&id("r.rs", "caller", 4)));
    assert!(has_caller(&s), "dimmed, never deleted");
    s.filter.hide_noise = true;
    s.ensure_layout();
    assert!(!has_caller(&s));
    assert!(
        s.layout
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .any(|n| n.key == sym(&s, "f")),
        "only the noise goes"
    );
    s.filter.hide_noise = false;
    s.ensure_layout();
    assert!(has_caller(&s));
}

#[test]
fn a_stale_cancelled_or_superseded_ai_answer_is_dropped() {
    let mut s = BlastRadiusState::default();
    assert!(s.start_ai().is_none(), "nothing to review yet");
    s.set_graph(graph());
    let (gen, fp) = s.start_ai().unwrap();
    assert!(s.start_ai().is_none(), "one review at a time");
    // Cancelled: the late answer is ignored and the schematic untouched.
    s.cancel_ai();
    assert!(!s.ai.running);
    assert!(!s.finish_ai(gen, fp, Ok(overlay_for(&s, Risk::High))));
    assert!(s.ai.overlay.is_none() && s.graph.is_some());
    // An answer about another graph.
    let (gen, fp) = s.start_ai().unwrap();
    assert!(!s.finish_ai(gen, fp ^ 1, Ok(overlay_for(&s, Risk::High))));
    assert!(s.ai.running, "still waiting for the right one");
    assert!(s.finish_ai(gen, fp, Ok(overlay_for(&s, Risk::High))));
    assert!(s.ai.overlay.is_some());
    // A new analysis drops the overlay and what it fed.
    let first = s.start();
    assert!(s.ai.overlay.is_none() && s.filter.noise.is_empty());
    assert!(s.finish(first, Ok(graph())));
    assert!(s.ai.overlay.is_none());
}

#[test]
fn a_failed_ai_review_leaves_a_one_line_warning_and_the_schematic() {
    let mut s = BlastRadiusState::default();
    s.set_graph(graph());
    s.ensure_layout();
    let (gen, fp) = s.start_ai().unwrap();
    assert!(s.finish_ai(gen, fp, Err("the answer holds no JSON".into())));
    assert!(!s.ai.running && s.ai.overlay.is_none());
    let warning = s.ai.warning.clone().unwrap();
    assert!(warning.contains("the answer holds no JSON") && !warning.contains('\n'));
    assert!(s.graph.is_some() && s.layout.is_some());
    let texts = painted_texts(&mut s, &quiet_opts());
    assert!(texts.iter().any(|t| t == &warning));
    // Never retried on its own: running stays off, the user asks again.
    assert!(s.start_ai().is_some());
}

#[test]
fn the_review_button_is_offered_only_with_a_provider_and_a_graph() {
    let w = &i18n::t().windows;
    let review = crate::ui::icons::with(crate::ui::icons::WHATS_NEW, w.blast_ai_review);
    let mut s = BlastRadiusState::default();
    s.set_graph(graph());
    let with = painted_texts(&mut s, &quiet_opts());
    assert!(with.contains(&review));
    let none = ShowOpts {
        ai_providers: Vec::new(),
        ..quiet_opts()
    };
    let without = painted_texts(&mut s, &none);
    assert!(!without.contains(&review));
    // Running: Cancel and the running label replace it.
    s.start_ai().unwrap();
    let running = painted_texts(&mut s, &quiet_opts());
    assert!(running.iter().any(|t| t == w.blast_ai_cancel));
    assert!(running.iter().any(|t| t == w.blast_ai_running));
    assert!(!running.contains(&review));
}

#[test]
fn ask_in_chat_quotes_the_review_without_sending_anything() {
    let mut s = reviewed(Risk::High);
    let g = s.graph.take().unwrap();
    let o = s.ai.overlay.clone().unwrap();
    let plain = ask_prompt(&g, &id("a.rs", "f", 1), None).unwrap();
    let with = ask_prompt(&g, &id("a.rs", "f", 1), Some(&o)).unwrap();
    assert!(with.starts_with(&plain));
    for line in [
        "> f takes a parameter now.",
        "> - S1: callers pass it",
        "> Adds a parameter.",
        "> - BUG (line 1): Callers still pass one argument.",
    ] {
        assert!(with.contains(line), "{line} in {with}");
    }
    // Another symbol gets the change-wide lines but not f's.
    let other = ask_prompt(&g, &id("a.rs", "g", 10), Some(&o)).unwrap();
    assert!(other.contains("> f takes a parameter now.") && !other.contains("Adds a parameter."));
}

#[test]
fn the_view_draws_the_overlay_in_every_state_without_panicking() {
    let opts = quiet_opts();
    let mut s = reviewed(Risk::High);
    run_frames(&mut s, &opts, 2);
    for name in ["f", "h", "caller", "test_f"] {
        s.selection = Some(Selection::Node(sym(&s, name)));
        run_frames(&mut s, &opts, 2);
    }
    // A clicked feedback line marks and scrolls the diff.
    s.selection = Some(Selection::Node(sym(&s, "f")));
    s.ai.mark = Some((id("a.rs", "f", 1), 1));
    s.ai.mark_scroll = true;
    run_frames(&mut s, &opts, 2);
    assert!(!s.ai.mark_scroll, "the scroll happens once");
    s.selection = Some(Selection::Edge(0));
    run_frames(&mut s, &opts, 2);
    s.filter.hide_noise = true;
    s.reveal_pending = Some(LayoutKey::Symbol(id("a.rs", "f", 1)));
    run_frames(&mut s, &opts, 2);
    assert!(s.reveal_pending.is_none());
    s.zoom = MIN_ZOOM;
    run_frames(&mut s, &opts, 2);
}

#[test]
fn a_reset_moves_the_generation_on_so_a_queued_answer_is_dropped() {
    let mut s = BlastRadiusState::default();
    let gen = s.start();
    s.reset();
    assert_ne!(s.gen, gen);
    assert!(!s.finish(gen, Ok(graph())));
    assert!(s.graph.is_none());
}
