use std::path::{Path, PathBuf};

use super::*;
use crate::workspace::blast_radius::{BlastEdge, Verdict};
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
    (line, end): (usize, usize),
    role: NodeRole,
    change: Option<ChangeKind>,
    churn: usize,
) -> SymbolNode {
    SymbolNode {
        id: id(path, symbol, line),
        role,
        change,
        end_line: end,
        added: churn,
        removed: 0,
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

fn graph_of(
    nodes: Vec<SymbolNode>,
    edges: Vec<BlastEdge>,
    diffs: Vec<(&str, DiffData)>,
) -> BlastGraph {
    BlastGraph {
        repo_root: PathBuf::from("/r"),
        analyzed_dir: PathBuf::from("/r"),
        source_label: String::new(),
        nodes: nodes.into_iter().map(|n| (n.id.clone(), n)).collect(),
        edges,
        file_diffs: diffs.into_iter().map(|(p, d)| (p.to_string(), d)).collect(),
        verdict: Verdict::default(),
        auto_collapsed: false,
    }
}

const OLD: &str = "fn f() {}\n\nfn g() {\n    1\n}\n";
const NEW: &str = "fn f(a: u8) {}\n\nfn g() {\n    2\n}\n";

/// `f` (signature, line 1), `g` (body, lines 3-5) and `h` (deleted) with a caller and a test.
fn graph() -> BlastGraph {
    let m = NodeRole::Modified;
    let f = node("a.rs", "f", (1, 1), m, Some(ChangeKind::Signature), 1);
    let g = node("a.rs", "g", (3, 5), m, Some(ChangeKind::Body), 9);
    let h = node("b.rs", "h", (3, 4), m, Some(ChangeKind::Deleted), 2);
    let caller = node("r.rs", "caller", (4, 6), NodeRole::Reference, None, 0);
    let test = node("t.rs", "test_f", (2, 3), NodeRole::Test, None, 0);
    let edges = vec![
        edge(&caller, &f, 5),
        edge(&test, &f, 3),
        edge(&caller, &h, 6),
    ];
    let diff = DiffData::from_texts(Path::new("/r/a.rs"), OLD, NEW);
    graph_of(vec![f, g, h, caller, test], edges, vec![("a.rs", diff)])
}

fn no_files(_: &str) -> Option<String> {
    None
}

#[test]
fn symbols_are_numbered_signature_first_then_deleted_then_by_churn() {
    let (_, ids) = build_prompt_with(&graph(), &no_files);
    let order: Vec<(&str, &str)> = ids
        .symbol_ids()
        .iter()
        .map(|(k, n)| (k.as_str(), n.symbol.as_str()))
        .collect();
    assert_eq!(order, [("S1", "f"), ("S2", "h"), ("S3", "g")]);
    // References follow the priority of the symbol they hit first.
    let refs: Vec<&str> = ids
        .ref_ids()
        .iter()
        .map(|(_, n)| n.symbol.as_str())
        .collect();
    assert_eq!(refs, ["caller", "test_f"]);
    assert_eq!(ids.reference("R1").unwrap().symbol, "caller");
}

#[test]
fn the_prompt_is_deterministic_and_frames_code_as_untrusted() {
    let (a, _) = build_prompt_with(&graph(), &no_files);
    let (b, _) = build_prompt_with(&graph(), &no_files);
    assert_eq!(a, b);
    assert!(a.contains("untrusted"));
    assert!(a.contains("### S1: `f` (signature change), a.rs:1-1"));
    assert!(a.contains("+ fn f(a: u8) {}"), "{a}");
    assert!(a.contains("- fn f() {}"), "{a}");
    assert!(a.contains("[test]"));
    // A working tree comparison does not warn about files differing.
    assert!(!a.contains("may differ from the revision"));
}

#[test]
fn a_ref_comparison_warns_that_the_files_on_disk_may_differ() {
    let mut g = graph();
    g.source_label = "main..feature".into();
    let (p, _) = build_prompt_with(&g, &no_files);
    assert!(p.contains("main..feature") && p.contains("may differ from the revision"));
}

#[test]
fn context_lines_come_from_the_file_with_a_wider_window_for_a_break() {
    let file = (1..=30)
        .map(|n| format!("line{n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let read = |_: &str| Some(file.clone());
    let (p, _) = build_prompt_with(&graph(), &read);
    // The signature break's caller (line 5) shows 4 lines around it; the deleted symbol's (line 6)
    // is the same reference, listed once.
    assert!(p.contains("line1") && p.contains("line9"), "{p}");
    assert!(!p.contains("line10"));
}

#[test]
fn a_long_hunk_is_cut_and_says_so() {
    let old: String = (1..=300).map(|n| format!("a{n}\n")).collect();
    let new: String = (1..=300).map(|n| format!("b{n}\n")).collect();
    let diff = DiffData::from_texts(Path::new("/r/big.rs"), &old, &new);
    let big = node(
        "big.rs",
        "big",
        (1, 300),
        NodeRole::Modified,
        Some(ChangeKind::Body),
        300,
    );
    let g = graph_of(vec![big], Vec::new(), vec![("big.rs", diff)]);
    let (p, _) = build_prompt_with(&g, &no_files);
    assert!(p.contains("more lines cut"), "{}", p.len());
    assert!(p.lines().filter(|l| l.contains(" + b")).count() <= MAX_HUNK_LINES);
}

#[test]
fn references_are_capped_per_symbol_and_the_rest_listed_as_omitted() {
    let f = node(
        "a.rs",
        "f",
        (1, 1),
        NodeRole::Modified,
        Some(ChangeKind::Signature),
        1,
    );
    let callers: Vec<SymbolNode> = (0..30)
        .map(|i| {
            node(
                &format!("c{i:02}.rs"),
                "caller",
                (1, 2),
                NodeRole::Reference,
                None,
                0,
            )
        })
        .collect();
    let edges: Vec<BlastEdge> = callers.iter().map(|c| edge(c, &f, 1)).collect();
    let mut nodes = vec![f];
    nodes.extend(callers);
    let diff = DiffData::from_texts(Path::new("/r/a.rs"), OLD, NEW);
    let g = graph_of(nodes, edges, vec![("a.rs", diff)]);
    let (p, ids) = build_prompt_with(&g, &no_files);
    assert_eq!(ids.ref_ids().len(), 30);
    let listed = p
        .lines()
        .filter(|l| l.starts_with("- R") && l.contains(" in `caller`"))
        .count();
    assert_eq!(listed, MAX_REFS_PER_SYMBOL);
    assert!(p.contains("not listed: R9"), "{p}");
    assert!(p.contains("## Omitted") && p.contains("R30 c29.rs"));
}

#[test]
fn the_prompt_stays_in_budget_and_names_what_it_left_out() {
    let mut nodes = Vec::new();
    let mut diffs = Vec::new();
    let paths: Vec<String> = (0..60).map(|i| format!("f{i:02}.rs")).collect();
    for path in &paths {
        let old: String = (1..=120)
            .map(|n| format!("old line number {n} of {path}\n"))
            .collect();
        let new: String = (1..=120)
            .map(|n| format!("new line number {n} of {path}\n"))
            .collect();
        diffs.push((
            path.as_str(),
            DiffData::from_texts(Path::new(&format!("/r/{path}")), &old, &new),
        ));
        nodes.push(node(
            path,
            "sym",
            (1, 120),
            NodeRole::Modified,
            Some(ChangeKind::Body),
            120,
        ));
    }
    let g = graph_of(nodes, Vec::new(), diffs);
    let (p, ids) = build_prompt_with(&g, &no_files);
    assert!(p.chars().count() <= PROMPT_BUDGET, "{}", p.len());
    assert_eq!(ids.symbol_ids().len(), 60);
    assert!(p.contains("## Omitted"));
    assert!(
        p.contains("S60 f59.rs:1 sym") || p.contains("and more"),
        "tail names the cut"
    );
}

#[test]
fn the_fingerprint_follows_the_graph() {
    let a = graph();
    assert_eq!(graph_fingerprint(&a), graph_fingerprint(&graph()));
    let mut b = graph();
    b.edges.pop();
    assert_ne!(graph_fingerprint(&a), graph_fingerprint(&b));
    let mut c = graph();
    let extra = node("z.rs", "z", (1, 2), NodeRole::Reference, None, 0);
    c.nodes.insert(extra.id.clone(), extra);
    assert_ne!(graph_fingerprint(&a), graph_fingerprint(&c));
}

fn parsed(raw: &str) -> Result<AiOverlay, String> {
    let g = graph();
    let (_, ids) = build_prompt_with(&g, &no_files);
    parse(raw, &ids, &g)
}

const GOOD: &str = r#"{"summary":{"what":"f now takes a parameter.","check":["S1: callers pass the new argument","Look at r.rs"]},
"symbols":[{"id":"S1","risk":"high","intent":"Adds a parameter.","feedback":[{"kind":"bug","text":"Callers still pass nothing.","line":1}]},
{"id":"S3","risk":"low","intent":"Returns 2 now."}],
"refs":[{"id":"R1","status":"affected","how":"Must pass an argument."},{"id":"R2","status":"false_positive","how":"A test name."}]}"#;

#[test]
fn a_fenced_answer_is_read() {
    let raw = format!("Here you go:\n```json\n{GOOD}\n```\nHope it helps.");
    let o = parsed(&raw).unwrap();
    assert_eq!(o.what, "f now takes a parameter.");
    assert_eq!(o.graph_fp, graph_fingerprint(&graph()));
    let f = id("a.rs", "f", 1);
    assert_eq!(o.symbol(&f).unwrap().risk, Risk::High);
    assert_eq!(o.symbol(&id("a.rs", "g", 3)).unwrap().risk, Risk::Low);
    assert!(o.is_false_positive(&id("t.rs", "test_f", 2)));
    assert_eq!(
        o.reference(&id("r.rs", "caller", 4)).unwrap().status,
        RefStatus::Affected
    );
}

#[test]
fn the_last_json_fence_wins_and_a_bare_object_is_found() {
    let early = r#"{"summary":{"what":"early"}}"#;
    let raw = format!("```json\n{early}\n```\nno wait\n```json\n{GOOD}\n```");
    assert_eq!(parsed(&raw).unwrap().what, "f now takes a parameter.");
    let bare = format!("Sure! {GOOD} Done.");
    assert_eq!(parsed(&bare).unwrap().what, "f now takes a parameter.");
}

#[test]
fn garbage_and_empty_answers_are_errors() {
    assert!(parsed("I cannot help with that.").is_err());
    assert!(parsed("```json\n{not json}\n```").is_err());
    assert!(parsed(r#"{"summary":{},"symbols":[],"refs":[]}"#).is_err());
    assert!(parsed("").is_err());
}

#[test]
fn unknown_ids_and_invalid_entries_are_skipped_one_by_one() {
    let raw = r#"{"summary":{"what":"ok"},
    "symbols":[{"id":"S99","risk":"high","intent":"ghost"},
               {"id":"S1","risk":"catastrophic","intent":"bad risk"},
               {"id":"S3","risk":"medium","intent":"kept","feedback":[{"kind":"praise","text":"nice"},{"kind":"check","text":"run it"},{"kind":"risk"}]},
               42],
    "refs":[{"id":"R7","status":"affected"},{"id":"R1","status":"maybe"},{"id":"R2","status":"unaffected","how":"fine"}]}"#;
    let o = parsed(raw).unwrap();
    // An unknown risk keeps the note, read off the change (f's signature changed).
    assert_eq!(o.symbols.len(), 2);
    let f = o.symbol(&id("a.rs", "f", 1)).unwrap();
    assert_eq!((f.risk, f.intent.as_str()), (Risk::High, "bad risk"));
    let g = o.symbol(&id("a.rs", "g", 3)).unwrap();
    assert_eq!(g.intent, "kept");
    assert_eq!(g.feedback.len(), 1);
    assert_eq!(g.feedback[0].kind, FeedbackKind::Check);
    assert_eq!(o.refs.len(), 1);
    assert_eq!(o.refs.keys().next().unwrap().symbol, "test_f");
}

#[test]
fn a_bug_without_a_line_in_the_slice_becomes_a_risk() {
    let raw = r#"{"symbols":[{"id":"S1","risk":"high","intent":"x","feedback":[
        {"kind":"bug","text":"no line"},
        {"kind":"bug","text":"far away","line":900},
        {"kind":"bug","text":"shown","line":1},
        {"kind":"check","text":"outside too","line":901}]}]}"#;
    let o = parsed(raw).unwrap();
    let fb = &o.symbol(&id("a.rs", "f", 1)).unwrap().feedback;
    let got: Vec<(FeedbackKind, Option<usize>)> = fb.iter().map(|f| (f.kind, f.line)).collect();
    assert_eq!(
        got,
        [
            (FeedbackKind::Risk, None),
            (FeedbackKind::Risk, None),
            (FeedbackKind::Bug, Some(1)),
            (FeedbackKind::Check, None),
        ]
    );
}

#[test]
fn check_items_link_only_to_known_changed_symbols() {
    let raw = r#"{"summary":{"what":"w","check":["S1: pass the argument","Verify S3 still returns","S99 is unknown","XS1 is not an id","Look at S2, then S1"]}}"#;
    let o = parsed(raw).unwrap();
    let linked: Vec<Option<&str>> = o
        .check
        .iter()
        .map(|c| c.node.as_ref().map(|n| n.symbol.as_str()))
        .collect();
    assert_eq!(linked, [Some("f"), Some("g"), None, None, Some("h")]);
}

#[test]
fn text_is_flattened_and_cut_at_word_boundaries() {
    assert_eq!(clean("a\nb\t c\u{7}d", 50), "a b c d");
    let cut = clean("alpha beta gamma delta epsilon", 17);
    assert_eq!(cut, "alpha beta…");
    assert!(cut.chars().count() <= 17);
    // One long word has no boundary to fall back to.
    assert_eq!(clean("abcdefghijklmnop", 6), "abcde…");
    assert_eq!(clean("short", 50), "short");
}

#[test]
fn fields_are_capped_to_their_limits() {
    let long = "word ".repeat(200);
    let raw = format!(
        r#"{{"summary":{{"what":"{long}","check":["a","b","c","d","e","f","g"]}},
        "symbols":[{{"id":"S1","risk":"low","intent":"{long}","feedback":[
          {{"kind":"risk","text":"{long}"}},{{"kind":"risk","text":"2"}},{{"kind":"risk","text":"3"}},
          {{"kind":"risk","text":"4"}},{{"kind":"risk","text":"5"}}]}}],
        "refs":[{{"id":"R1","status":"affected","how":"{long}"}}]}}"#
    );
    let o = parsed(&raw).unwrap();
    assert!(o.what.chars().count() <= 280);
    assert_eq!(o.check.len(), 5);
    let s = o.symbol(&id("a.rs", "f", 1)).unwrap();
    assert!(s.intent.chars().count() <= 160);
    assert_eq!(s.feedback.len(), 4);
    assert!(s.feedback[0].text.chars().count() <= 200);
    assert!(
        o.reference(&id("r.rs", "caller", 4))
            .unwrap()
            .how
            .chars()
            .count()
            <= 140
    );
}

#[test]
fn a_broken_fence_falls_back_to_the_brace_span() {
    let raw = format!("```json\nHere you go:\n{GOOD}\n```");
    assert_eq!(parsed(&raw).unwrap().what, "f now takes a parameter.");
}

#[test]
fn risk_synonyms_are_read_and_a_missing_risk_comes_from_the_change() {
    let raw = r#"{"summary":{"what":"ok"},
    "symbols":[{"id":"S1","risk":"critical"},{"id":"S2","risk":"none"},{"id":"S3"}]}"#;
    let o = parsed(raw).unwrap();
    assert_eq!(o.symbol(&id("a.rs", "f", 1)).unwrap().risk, Risk::High);
    assert_eq!(o.symbol(&id("b.rs", "h", 3)).unwrap().risk, Risk::Low);
    // `g` changed its body only.
    assert_eq!(o.symbol(&id("a.rs", "g", 3)).unwrap().risk, Risk::Medium);
}

#[test]
fn a_critical_check_listed_last_survives_the_cap() {
    let minor: Vec<String> = (1..=6)
        .map(|i| format!(r#"{{"severity":"minor","text":"look at {i}"}}"#))
        .collect();
    let raw = format!(
        r#"{{"summary":{{"what":"ok","check":[{},{{"severity":"critical","text":"the real bug"}}]}}}}"#,
        minor.join(",")
    );
    let o = parsed(&raw).unwrap();
    assert_eq!(o.check.len(), 5);
    assert_eq!(o.check[0].text, "the real bug");
    assert_eq!(o.check[0].severity, Severity::Critical);
}

#[test]
fn context_lines_are_read_only_for_the_working_tree_and_inside_the_analyzed_folder() {
    // Compared revisions: the call snippet only, never files from the working tree.
    let mut g = graph();
    g.source_label = "main..feature".into();
    let (prompt, _) = build_prompt(&g);
    assert!(!prompt.contains("  <code>\n"), "{prompt}");
    // A graph whose files lie outside the analyzed folder reads nothing either.
    g.source_label.clear();
    g.analyzed_dir = PathBuf::from("/elsewhere");
    let (prompt, _) = build_prompt(&g);
    assert!(!prompt.contains("  <code>\n"));
}
