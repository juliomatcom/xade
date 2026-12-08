//! Unit tests of `workspace`.

use super::*;
use crate::app::{DiffState, PendingPermission, SessionVm};
use crate::workspace::diff::model::DiffData;
use egui_commonmark::CommonMarkCache;
use time::OffsetDateTime;
use xade_core::{
    Effort, Message, ProviderId, Role, Session, SessionStatus, UsageTotals, WorkspaceId,
};

fn msg(role: Role, text: &str, tool: Option<(&str, &str)>, payload: Option<&str>) -> Message {
    Message {
        id: uuid::Uuid::new_v4(),
        session_id: SessionId::new(),
        seq: 1,
        role,
        content_text: text.into(),
        thinking_text: None,
        tool_name: tool.map(|t| t.0.to_string()),
        tool_use_id: tool.map(|t| t.1.to_string()),
        tool_payload_json: payload.map(str::to_string),
        is_error: false,
        created_at: OffsetDateTime::now_utc(),
        provider_id: None,
        sender_handle: None,
    }
}

fn vm() -> SessionVm {
    let now = OffsetDateTime::now_utc();
    let session = Session {
        origin: xade_core::SessionOrigin::default(),
        id: SessionId::new(),
        workspace_id: WorkspaceId::new(),
        provider_id: ProviderId::Claude,
        provider_session_id: None,
        title: "Fix the thing".into(),
        preview_snippet: String::new(),
        model_id: "opus".into(),
        effort: Effort::Default,
        sent_model_id: String::new(),
        sent_effort: Effort::Default,
        auto_mode: false,
        usage: UsageTotals::default(),
        created_at: now,
        updated_at: now,
        multi_session_id: None,
        agent_handle: None,
    };
    let edit = r#"{"file_path":"/tmp/nope/a.rs","old_string":"a","new_string":"b"}"#;
    let patch = r#"{"structuredPatch":[{"oldStart":3,"newStart":3,"lines":["-a","+b"]}]}"#;
    SessionVm {
        session,
        cwd: "/tmp/nope".into(),
        status: SessionStatus::NeedsApproval,
        queued: Default::default(),
        messages: vec![
            msg(
                Role::User,
                "hello `code`\n\n```rust\nfn x() {}\n```",
                None,
                None,
            ),
            msg(
                Role::Assistant,
                "Sure:\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```sh\nls",
                None,
                None,
            ),
            msg(
                Role::ToolCall,
                "",
                Some(("Bash", "t1")),
                Some(r#"{"command":"ls"}"#),
            ),
            msg(Role::ToolResult, "a.rs", Some(("Bash", "t1")), None),
            msg(Role::ToolCall, "", Some(("Edit", "t2")), Some(edit)),
            msg(Role::ToolResult, "ok", Some(("Edit", "t2")), Some(patch)),
            msg(
                Role::ToolCall,
                "",
                Some(("Write", "t3")),
                Some(r#"{"file_path":"/tmp/nope/b.txt","content":"x"}"#),
            ),
        ],
        live_text: "streaming ```".into(),
        pre_steer_assistant: Default::default(),
        thinking_tokens: Some(42),
        status_text: None,
        pending_permission: Some(PendingPermission {
            request_id: "r".into(),
            tool_use_id: "t3".into(),
            tool_name: "Write".into(),
            input_json: String::new(),
            reviewable: false,
        }),
        input: "draft".into(),
        error: Some("boom".into()),
        path_links: Default::default(),
        rich_blocks: Default::default(),
        diff: DiffData::build("Edit", edit, Some(patch), Path::new("/tmp/nope")).map(|data| {
            DiffState {
                tool_use_id: "t2".into(),
                data,
            }
        }),
        changes: Default::default(),
        turn_base: None,
        turn_snapshotting: false,
        computer_on: false,
        computer_waits: false,
        turn_files: Default::default(),
        sent_model: String::new(),
        sent_effort: xade_core::Effort::Default,
        collapsed: false,
        window_rect: None,
        apply_rect: None,
        sync: Default::default(),
        mention: Default::default(),
        attach_note: None,
        focus_input: false,
        subagent_msgs: Vec::new(),
        view_subagents: false,
        fork_preparing: false,
        renaming: None,
        scroll_to_end: false,
        transcript: Default::default(),
        row_heights: Default::default(),
    }
}

fn frame(ctx: &egui::Context, run: impl FnMut(&egui::Context)) {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400.0, 900.0),
        )),
        ..Default::default()
    };
    ctx.run_pass(input, run).drop_without_applying_deltas();
}

#[test]
fn maximized_window_fills_the_area_below_collapsed_headers() {
    let area = Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(900.0, 600.0));
    let l = layout(area, 3, Some(1));
    assert!(l[0].1 && !l[1].1 && l[2].1);
    assert_eq!(l[1].0.right_bottom(), area.right_bottom());
    assert_eq!(l[1].0.left(), area.left());
    assert!(l[1].0.top() >= l[0].0.bottom());
    assert_eq!(layout(area, 1, Some(0)), vec![(area, false)]);
    assert!(layout(area, 2, None).iter().all(|(_, c)| !c));
}

/// `(columns, rows)` of a tiling: tiles on the first row, distinct row tops.
fn shape(tiles: &[Rect]) -> (usize, usize) {
    let cols = tiles.iter().filter(|r| r.top() == tiles[0].top()).count();
    let mut tops: Vec<i32> = tiles.iter().map(|r| r.top().round() as i32).collect();
    tops.dedup();
    (cols, tops.len())
}

#[test]
fn grid_shapes_fill_a_roomy_area() {
    let area = Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(2000.0, 1200.0));
    let want = [
        (1, (1, 1)),
        (2, (2, 1)),
        (3, (3, 1)),
        (4, (2, 2)),
        (5, (3, 2)),
        (6, (3, 2)),
        (7, (3, 3)),
        (9, (3, 3)),
        (10, (4, 3)),
        (17, (5, 4)),
    ];
    for (n, cols_rows) in want {
        let tiles = tile_rects(area, n);
        assert_eq!(shape(&tiles), cols_rows, "n={n}");
        assert!(tiles.iter().all(|r| area.expand(0.01).contains_rect(*r)));
        // Every row spans the area; nothing overlaps.
        for (i, a) in tiles.iter().enumerate() {
            for b in &tiles[i + 1..] {
                let o = a.intersect(*b);
                assert!(o.width() < 0.5 || o.height() < 0.5, "n={n}: {a:?} {b:?}");
            }
        }
    }
    let five = tile_rects(area, 5);
    assert!((five[2].right() - area.right()).abs() < 0.01);
    assert!((five[4].right() - area.right()).abs() < 0.01);
    assert!((five[4].bottom() - area.bottom()).abs() < 0.01);
}

#[test]
fn narrow_areas_drop_columns_and_tiny_ones_overlap_rows() {
    let min = |r: &Rect| r.width() >= MIN_TILE[0] - 0.5 && r.height() >= MIN_TILE[1] - 0.5;
    // Room for two 380 px columns only: 3 windows become 2x2 slots, none under the minimum.
    let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 800.0));
    let tiles = tile_rects(area, 3);
    assert_eq!(shape(&tiles), (2, 2));
    assert!(tiles.iter().all(min));
    // Short and wide: 4 windows prefer one row over four squashed ones.
    let wide = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1700.0, 500.0));
    let tiles = tile_rects(wide, 4);
    assert_eq!(shape(&tiles), (4, 1));
    assert!(tiles.iter().all(min));
    // One column, not enough height: minimum size kept, rows overlap evenly inside the area.
    let tiny = Rect::from_min_size(egui::pos2(5.0, 5.0), egui::vec2(400.0, 700.0));
    let tiles = tile_rects(tiny, 4);
    assert!(tiles.iter().all(min));
    assert!(tiles.iter().all(|r| tiny.expand(0.01).contains_rect(*r)));
    assert_eq!(tiles[0].top(), tiny.top());
    assert!((tiles[3].bottom() - tiny.bottom()).abs() < 0.01);
    assert!(tiles[1].top() > tiles[0].top());
    // Narrower than a tile: it takes the whole width.
    let thin = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(300.0, 900.0));
    assert_eq!(tile_rects(thin, 1)[0], thin);
}

#[test]
fn tiled_windows_land_on_their_tiles_and_stay_there() {
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let env = Env {
        cmd_tx: &tx,
        providers: &[],
        fork_targets: &[],
        vscode: None,
        maximized: None,
        send_mode: SendMode::Queue,
        send_on_enter: false,
        break_all: true,
        ide_context: None,
        focused: false,
        media: &Default::default(),
    };
    let mut cache = CommonMarkCache::default();
    let area = Rect::from_min_size(egui::pos2(20.0, 50.0), egui::vec2(1200.0, 700.0));
    let tiles = tile_rects(area, 3);
    let mut vms: Vec<SessionVm> = (0..3).map(|_| vm()).collect();
    for f in 0..6 {
        frame(&ctx, |ctx| {
            for (i, vm) in vms.iter_mut().enumerate() {
                let applying = (f == 0).then_some(tiles[i]);
                let win = window(
                    win_id(WindowKind::Session(vm.session.id)),
                    theme::bg_window(),
                    false,
                    false,
                    area,
                    applying,
                    area.min,
                );
                let resp = win.show(ctx, |ui| {
                    session::show(ui, vm, &mut cache, &env);
                });
                let rect = resp.map(|r| r.response.rect).unwrap_or(Rect::NOTHING);
                if f >= 2 {
                    assert!(
                        !differs(rect, tiles[i]),
                        "frame {f} window {i}: {rect:?} vs {:?}",
                        tiles[i]
                    );
                }
            }
        });
    }
}

#[test]
fn session_view_renders_banner_modal_and_collapsed_header() {
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let env = Env {
        cmd_tx: &tx,
        providers: &[],
        fork_targets: &[],
        vscode: None,
        maximized: None,
        send_mode: SendMode::Queue,
        send_on_enter: false,
        break_all: true,
        ide_context: None,
        focused: false,
        media: &Default::default(),
    };
    let mut cache = CommonMarkCache::default();
    let mut v = vm();
    let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 700.0));
    for f in 0..4 {
        v.collapsed = f == 3;
        frame(&ctx, |ctx| {
            let win = window(
                win_id(WindowKind::Session(v.session.id)),
                theme::bg_window(),
                v.collapsed,
                false,
                area,
                None,
                area.min,
            );
            win.show(ctx, |ui| {
                session::show(ui, &mut v, &mut cache, &env);
            });
            let _ = diff_modal_for(ctx, v.session.id, &mut v, &env);
        });
    }
}

#[test]
fn sessions_and_editors_share_the_grid_in_open_order() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("xade-ws-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
    let (s1, s2) = (vm(), vm());
    let (id1, id2) = (s1.session.id, s2.session.id);
    app.sessions.insert(id1, s1);
    app.sessions.insert(id2, s2);
    let e = app.editors.create(None, "# hi\n".into());
    app.focus(WindowKind::Session(id1));
    app.focus(WindowKind::Editor(e));
    app.focus(WindowKind::Session(id2));
    let order = [
        WindowKind::Session(id1),
        WindowKind::Editor(e),
        WindowKind::Session(id2),
    ];
    assert_eq!(app.open_windows, order);
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0));
    for _ in 0..6 {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        ctx.run_ui(input, |ui| show(&mut app, ui))
            .drop_without_applying_deltas();
    }
    let tiles = tile_rects(screen, 3);
    let rects = [
        app.sessions[&id1].window_rect,
        app.editors.map[&e].window_rect,
        app.sessions[&id2].window_rect,
    ];
    for (i, r) in rects.iter().enumerate() {
        let r = r.expect("drawn");
        assert!(!differs(r, tiles[i]), "window {i}: {r:?} vs {:?}", tiles[i]);
    }
    // Closing the editor re-tiles the sessions into two tiles.
    app.request_close_editor(e);
    assert_eq!(app.open_windows.len(), 2);
    assert!(app.tiling.auto);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fork_is_offered_only_when_idle_with_history_and_a_target() {
    let both = [ProviderId::Claude, ProviderId::Antigravity];
    let mut v = vm();
    v.status = SessionStatus::Idle;
    assert!(!v.messages.is_empty());
    assert_eq!(session::fork_blocker(&v, &both), None);
    assert!(session::fork_blocker(&v, &[]).is_some());
    for busy in [
        SessionStatus::Streaming,
        SessionStatus::NeedsApproval,
        SessionStatus::Starting,
        SessionStatus::Error("x".into()),
    ] {
        v.status = busy;
        assert!(session::fork_blocker(&v, &both).is_some());
    }
    v.status = SessionStatus::Idle;
    v.messages.clear();
    assert!(session::fork_blocker(&v, &both).is_some());
}

#[test]
fn fork_stays_off_while_a_fork_is_preparing() {
    let both = [ProviderId::Claude, ProviderId::Antigravity];
    let mut v = vm();
    v.status = SessionStatus::Idle;
    assert_eq!(session::fork_blocker(&v, &both), None);
    v.fork_preparing = true;
    assert!(session::fork_blocker(&v, &both).is_some_and(|why| why.starts_with("Preparing fork")));
}

#[test]
fn header_badges_share_one_muted_color_and_sit_right_of_the_title() {
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    // The badge's color and left edge, and the title's right edge, in one header.
    let probe = |origin: xade_core::SessionOrigin, focused: bool, label: &str| {
        let mut v = vm();
        v.session.origin = origin;
        v.collapsed = true;
        let env = Env {
            cmd_tx: &tx,
            providers: &[],
            fork_targets: &[],
            vscode: None,
            maximized: None,
            send_mode: SendMode::Queue,
            send_on_enter: false,
            break_all: true,
            ide_context: None,
            focused,
            media: &Default::default(),
        };
        let mut cache = CommonMarkCache::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 200.0),
            )),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| {
            session::show(ui, &mut v, &mut cache, &env);
        });
        // (color, rect) of the text shape whose text is `needle`.
        fn find(s: &egui::Shape, needle: &str) -> Option<(egui::Color32, Rect)> {
            match s {
                egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                    let color = t.galley.job.sections.first()?.format.color;
                    Some((color, Rect::from_min_size(t.pos, t.galley.size())))
                }
                egui::Shape::Vec(v) => v.iter().find_map(|c| find(c, needle)),
                _ => None,
            }
        }
        let badge = out.shapes.iter().find_map(|c| find(&c.shape, label));
        let title = out
            .shapes
            .iter()
            .find_map(|c| find(&c.shape, "Fix the thing"));
        out.drop_without_applying_deltas();
        (badge.expect("badge drawn"), title.expect("title drawn"))
    };
    for (origin, label) in [
        (xade_core::SessionOrigin::Xade, "Xade"),
        (xade_core::SessionOrigin::ClaudeCode, "Claude Code"),
        (xade_core::SessionOrigin::Codex, "Codex"),
    ] {
        for focused in [true, false] {
            let ((color, badge), (_, title)) = probe(origin, focused, label);
            assert_eq!(color, theme::text_muted(), "{label} focused={focused}");
            assert!(
                badge.left() > title.right(),
                "{label}: badge beside the buttons"
            );
            // Right beside the window buttons, not mid-strip.
            assert!(badge.right() > 400.0, "{label} badge at {badge:?}");
        }
    }
}

/// Drives the collapsed header of `v` over frames: click the title, type, press a key.
fn rename_run(
    origin: xade_core::SessionOrigin,
    steps: impl Fn(egui::Pos2) -> Vec<Vec<egui::Event>>,
) -> (SessionVm, Vec<Option<String>>) {
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut v = vm();
    v.session.origin = origin;
    v.collapsed = true;
    let env = Env {
        cmd_tx: &tx,
        providers: &[],
        fork_targets: &[],
        vscode: None,
        maximized: None,
        send_mode: SendMode::Queue,
        send_on_enter: false,
        break_all: true,
        ide_context: None,
        focused: true,
        media: &Default::default(),
    };
    let mut cache = CommonMarkCache::default();
    let mut renames = Vec::new();
    let mut frame = |v: &mut SessionVm, evs: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 200.0),
            )),
            events: evs,
            ..Default::default()
        };
        let mut found = None;
        let out = ctx.run_ui(input, |ui| {
            renames.push(session::show(ui, v, &mut cache, &env).rename);
        });
        fn find(s: &egui::Shape, needle: &str, at: &mut Option<egui::Pos2>) {
            match s {
                egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                    *at = Some(egui::Rect::from_min_size(t.pos, t.galley.size()).center());
                }
                egui::Shape::Vec(v) => v.iter().for_each(|c| find(c, needle, at)),
                _ => {}
            }
        }
        out.shapes
            .iter()
            .for_each(|c| find(&c.shape, "Fix the thing", &mut found));
        out.drop_without_applying_deltas();
        found
    };
    // Two frames so the layout settles, then find the title.
    frame(&mut v, vec![]);
    let at = frame(&mut v, vec![]).expect("title drawn");
    for evs in steps(at) {
        frame(&mut v, evs);
        // A settling frame after each step, like real input arriving between frames.
        frame(&mut v, vec![]);
    }
    (v, renames)
}

fn click(at: egui::Pos2) -> Vec<egui::Event> {
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(at), button(true), button(false)]
}

#[test]
fn clicking_an_xade_session_title_starts_editing_it() {
    let (v, _) = rename_run(xade_core::SessionOrigin::Xade, |at| vec![click(at)]);
    assert_eq!(v.renaming.as_deref(), Some("Fix the thing"));
}

#[test]
fn an_imported_session_title_stays_read_only() {
    for origin in [
        xade_core::SessionOrigin::ClaudeCode,
        xade_core::SessionOrigin::Codex,
    ] {
        let (v, renames) = rename_run(origin, |at| vec![click(at)]);
        assert_eq!(v.renaming, None, "{origin:?}");
        assert!(renames.iter().all(Option::is_none), "{origin:?}");
    }
}

fn key(k: egui::Key) -> Vec<egui::Event> {
    vec![egui::Event::Key {
        key: k,
        physical_key: Some(k),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]
}

fn typed(text: &str) -> Vec<egui::Event> {
    vec![egui::Event::Text(text.into())]
}

#[test]
fn enter_commits_the_typed_title_replacing_the_selected_old_one() {
    let (v, renames) = rename_run(xade_core::SessionOrigin::Xade, |at| {
        vec![click(at), typed("Better name"), key(egui::Key::Enter)]
    });
    assert_eq!(v.renaming, None);
    let got: Vec<_> = renames.into_iter().flatten().collect();
    assert_eq!(got, vec!["Better name".to_string()]);
}

#[test]
fn escape_cancels_the_edit() {
    let (v, renames) = rename_run(xade_core::SessionOrigin::Xade, |at| {
        vec![click(at), typed("Nope"), key(egui::Key::Escape)]
    });
    assert_eq!(v.renaming, None);
    assert!(renames.iter().all(Option::is_none));
}

#[test]
fn clicking_away_commits_the_edit() {
    let (v, renames) = rename_run(xade_core::SessionOrigin::Xade, |at| {
        vec![click(at), typed("Away"), click(egui::pos2(300.0, 150.0))]
    });
    assert_eq!(v.renaming, None);
    let got: Vec<_> = renames.into_iter().flatten().collect();
    assert_eq!(got, vec!["Away".to_string()]);
}

/// Whether a drag and double clicks on a session header title would open the Copy / Quote
/// popup (a settled selection outside a marked text box).
fn header_selection_settles(origin: xade_core::SessionOrigin) -> bool {
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut v = vm();
    v.session.origin = origin;
    v.collapsed = true;
    let env = Env {
        cmd_tx: &tx,
        providers: &[],
        fork_targets: &[],
        vscode: None,
        maximized: None,
        send_mode: SendMode::Queue,
        send_on_enter: false,
        break_all: true,
        ide_context: None,
        focused: true,
        media: &Default::default(),
    };
    let mut cache = CommonMarkCache::default();
    let mut settled = false;
    let mut at = None;
    let mut frame = |v: &mut SessionVm, events: Vec<egui::Event>, at: &mut Option<egui::Pos2>| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 200.0),
            )),
            events,
            ..Default::default()
        };
        let mut marked = false;
        let out = ctx.run_ui(input, |ui| {
            session::show(ui, v, &mut cache, &env);
            marked = crate::ui::selection_menu::in_text_box(ui.ctx());
        });
        // A settled selection the app would turn into the popup: not from a text box.
        settled |= !marked
            && out
                .platform_output
                .commands
                .iter()
                .any(|c| matches!(c, egui::OutputCommand::TextSelectionSettled(_)));
        fn find(s: &egui::Shape, at: &mut Option<egui::Pos2>) {
            match s {
                egui::Shape::Text(t) if t.galley.text().contains("Fix the thing") => {
                    *at = Some(t.pos);
                }
                egui::Shape::Vec(v) => v.iter().for_each(|c| find(c, at)),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|c| find(&c.shape, at));
        out.drop_without_applying_deltas();
    };
    frame(&mut v, vec![], &mut at);
    frame(&mut v, vec![], &mut at);
    let start = at.expect("title drawn") + egui::vec2(4.0, 6.0);
    let end = start + egui::vec2(60.0, 0.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    // A drag across the title, then a double click on it.
    frame(
        &mut v,
        vec![egui::Event::PointerMoved(start), button(start, true)],
        &mut at,
    );
    frame(&mut v, vec![egui::Event::PointerMoved(end)], &mut at);
    frame(&mut v, vec![button(end, false)], &mut at);
    for _ in 0..2 {
        frame(
            &mut v,
            vec![button(start, true), button(start, false)],
            &mut at,
        );
    }
    frame(&mut v, vec![], &mut at);
    settled
}

#[test]
fn selecting_the_window_top_bar_text_never_offers_the_selection_menu() {
    for origin in [
        xade_core::SessionOrigin::Xade,
        xade_core::SessionOrigin::ClaudeCode,
        xade_core::SessionOrigin::Codex,
    ] {
        assert!(!header_selection_settles(origin), "{origin:?}");
    }
}

#[test]
fn sidebar_move_debounces_and_always_retiles_even_when_auto_is_off() {
    let mut t = Tiling::default();
    let t0 = Instant::now();
    assert_eq!(t.poll_sidebar(220.0, t0), SidebarRetile::Idle);
    // Sub-epsilon noise stays idle.
    assert_eq!(
        t.poll_sidebar(220.2, t0 + Duration::from_millis(10)),
        SidebarRetile::Idle
    );

    // User previously dragged a window, turning auto-tiling off.
    t.auto = false;

    // Sidebar drag across multiple frames keeps resetting the debounce window.
    let t1 = t0 + Duration::from_millis(20);
    assert!(matches!(
        t.poll_sidebar(240.0, t1),
        SidebarRetile::Waiting(_)
    ));
    let t2 = t1 + Duration::from_millis(80);
    assert!(matches!(
        t.poll_sidebar(280.0, t2),
        SidebarRetile::Waiting(_)
    ));
    // Still within debounce since t2.
    let t3 = t2 + Duration::from_millis(80);
    assert!(matches!(
        t.poll_sidebar(280.0, t3),
        SidebarRetile::Waiting(_)
    ));
    assert!(!t.auto);

    // Once settled past SIDEBAR_RETILE_DEBOUNCE, Fire re-enables auto and re-tiles.
    let t4 = t2 + SIDEBAR_RETILE_DEBOUNCE;
    assert_eq!(t.poll_sidebar(280.0, t4), SidebarRetile::Fire);
    assert!(t.auto);
    assert_eq!(
        t.poll_sidebar(280.0, t4 + Duration::from_millis(50)),
        SidebarRetile::Idle
    );
}

#[test]
fn editor_header_right_click_opens_menu_and_reveals_in_sidebar() {
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let mut editors = crate::workspace::editor::Editors::default();
    let path = PathBuf::from("/w/proj/src/lib.rs");
    let id = editors.create(Some(path.clone()), "fn main() {}".into());
    let mut vm = editors.map.remove(&id).unwrap();
    let mut md = CommonMarkCache::default();
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 300.0));

    let mut run = |events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let mut view_out = None;
        let out = ctx.run_ui(input, |ui| {
            let options = crate::workspace::editor::TextOptions::default();
            let o = crate::workspace::editor::show(ui, &mut vm, &mut md, false, true, options);
            view_out = Some(o.view);
        });
        let mut texts = Vec::new();
        fn walk(s: &egui::Shape, v: &mut Vec<(String, Rect)>) {
            match s {
                egui::Shape::Text(t) => v.push((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                egui::Shape::Vec(l) => l.iter().for_each(|c| walk(c, v)),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        out.drop_without_applying_deltas();
        (view_out.unwrap(), texts)
    };

    run(vec![]);
    let header_pos = egui::pos2(100.0, 14.0);
    let rclick = |pressed| egui::Event::PointerButton {
        pos: header_pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    run(vec![egui::Event::PointerMoved(header_pos), rclick(true)]);
    run(vec![rclick(false)]);
    let (_, texts) = run(vec![]);
    let (_, reveal_rect) = texts
        .iter()
        .find(|(t, _)| t == "Reveal in sidebar")
        .expect("header context menu shows Reveal in sidebar");
    let pos = reveal_rect.center();
    let lclick = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    run(vec![egui::Event::PointerMoved(pos), lclick(true)]);
    let (out, _) = run(vec![lclick(false)]);
    assert_eq!(out.reveal_in_sidebar, Some(path));
}

#[test]
#[allow(clippy::unwrap_used)]
fn windows_drag_only_by_left_dragging_the_top_bar() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("xade-drag-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
    let eid = app.editors.create(None, String::new());
    app.open_windows.push(WindowKind::Editor(eid));
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
    // Shrink the window so it has room to move inside `screen`.
    let frame = |app: &mut App, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        ctx.run_ui(input, |ui| show(app, ui))
            .drop_without_applying_deltas();
    };
    for _ in 0..3 {
        frame(&mut app, vec![]);
    }
    // Give the window a smaller rect with space around it on all sides.
    let initial = Rect::from_min_size(egui::pos2(200.0, 200.0), egui::vec2(400.0, 260.0));
    app.tiling.auto = false;
    app.editors.map.get_mut(&eid).unwrap().apply_rect = Some(initial);
    frame(&mut app, vec![]);
    frame(&mut app, vec![]);
    let before = app.editors.map[&eid].window_rect.unwrap();

    let drag =
        |app: &mut App, start: egui::Pos2, delta: egui::Vec2, button: egui::PointerButton| {
            let btn = |pos, pressed| egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(app, vec![egui::Event::PointerMoved(start)]);
            frame(app, vec![btn(start, true)]);
            let steps = 50;
            for s in 1..=steps {
                let p = start + delta * (s as f32 / steps as f32);
                frame(app, vec![egui::Event::PointerMoved(p)]);
            }
            let end = start + delta;
            frame(app, vec![btn(end, false)]);
            frame(app, vec![]);
        };

    // 1. Left-dragging inside the body must not move the window.
    let body = before.center();
    drag(
        &mut app,
        body,
        egui::vec2(120.0, 120.0),
        egui::PointerButton::Primary,
    );
    assert_eq!(app.editors.map[&eid].window_rect.unwrap().min, before.min);

    // 2. Right-dragging the top bar must not move the window.
    let bar = egui::pos2(before.min.x + 120.0, before.min.y + 14.0);
    drag(
        &mut app,
        bar,
        egui::vec2(120.0, 120.0),
        egui::PointerButton::Secondary,
    );
    assert_eq!(app.editors.map[&eid].window_rect.unwrap().min, before.min);

    // 3. Left-dragging the top bar travels the full delta across 50 small steps (down & up).
    drag(
        &mut app,
        bar,
        egui::vec2(100.0, 150.0),
        egui::PointerButton::Primary,
    );
    let down = app.editors.map[&eid].window_rect.unwrap();
    assert!(
        (down.min.x - (before.min.x + 100.0)).abs() <= 4.0
            && (down.min.y - (before.min.y + 150.0)).abs() <= 4.0,
        "header drag down should travel full delta: before={before:?} down={down:?}"
    );

    let bar_down = egui::pos2(down.min.x + 120.0, down.min.y + 14.0);
    drag(
        &mut app,
        bar_down,
        egui::vec2(-60.0, -150.0),
        egui::PointerButton::Primary,
    );
    let up = app.editors.map[&eid].window_rect.unwrap();
    assert!(
        (up.min.x - (down.min.x - 60.0)).abs() <= 4.0
            && (up.min.y - (down.min.y - 150.0)).abs() <= 4.0,
        "header drag up should travel full delta: down={down:?} up={up:?}"
    );

    // 4. Left-edge and top-edge resizing travel the full delta.
    let left_edge = egui::pos2(up.left(), up.center().y);
    drag(
        &mut app,
        left_edge,
        egui::vec2(-80.0, 0.0),
        egui::PointerButton::Primary,
    );
    let widened = app.editors.map[&eid].window_rect.unwrap();
    assert!(
        (widened.width() - (up.width() + 80.0)).abs() <= 4.0,
        "left-edge resize should widen by ~80: up={up:?} widened={widened:?}"
    );

    let top_edge = egui::pos2(widened.center().x, widened.top());
    drag(
        &mut app,
        top_edge,
        egui::vec2(0.0, -60.0),
        egui::PointerButton::Primary,
    );
    let taller = app.editors.map[&eid].window_rect.unwrap();
    assert!(
        (taller.height() - (widened.height() + 60.0)).abs() <= 4.0,
        "top-edge resize should heighten by ~60: widened={widened:?} taller={taller:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
