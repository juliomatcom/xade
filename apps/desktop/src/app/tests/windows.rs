use super::*;

#[test]
fn chord_and_plain_shortcuts_drive_the_app() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = egui::Context::default();
    let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
    let frame = |app: &mut App, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        ctx.run_pass(input, |ctx| app.handle_shortcuts(ctx))
            .drop_without_applying_deltas();
    };
    frame(&mut app, vec![key(egui::Key::B)]);
    assert!(!app.sidebar_visible);
    frame(&mut app, vec![key(egui::Key::K)]);
    assert!(app.chord.armed(Instant::now()) && !app.keymaps_open);
    frame(&mut app, vec![key(egui::Key::S)]);
    assert!(app.keymaps_open);
    frame(&mut app, vec![key(egui::Key::P)]);
    assert!(app.file_picker.is_some() && app.picker.is_none());
    app.file_picker = None;
    // Cmd+P must be released first, or egui reads the next P press as a key repeat.
    let p = |pressed, modifiers| egui::Event::Key {
        key: egui::Key::P,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    frame(&mut app, vec![p(false, egui::Modifiers::COMMAND)]);
    let cmd_shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    frame(&mut app, vec![p(true, cmd_shift)]);
    assert!(app.picker.is_some() && app.file_picker.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn open_windows_are_saved_and_restored_in_order() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = egui::Context::default();
    let file = crate::windows::saved::path(&dir.join("settings.json"));
    let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
    app.windows_file = Some(file.clone());
    let (a, b) = (SessionId::new(), SessionId::new());
    app.add_window(WindowKind::Session(a));
    app.add_window(WindowKind::Session(b));
    app.drop_window(WindowKind::Session(a));
    app.add_window(WindowKind::Session(a));
    let want = vec![Saved::Session(b), Saved::Session(a)];
    // The write runs on the blocking pool.
    let deadline = Instant::now() + Duration::from_secs(5);
    while crate::windows::saved::load(&file) != want && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(crate::windows::saved::load(&file), want);
    let mut again = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace2.db"));
    again.restore_windows(file);
    assert_eq!(
        again.open_windows,
        vec![WindowKind::Session(b), WindowKind::Session(a)]
    );
    assert!(again.view == View::Workspace);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn restore_windows_off_reopens_nothing_and_clears_the_list() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = egui::Context::default();
    let file = crate::windows::saved::path(&dir.join("settings.json"));
    crate::windows::saved::save(&file, &[Saved::Session(SessionId::new())]).unwrap();
    let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
    app.config.restore_windows = false;
    app.restore_windows(file.clone());
    assert!(app.open_windows.is_empty() && app.restoring.is_empty());
    app.add_window(WindowKind::Session(SessionId::new()));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !crate::windows::saved::load(&file).is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(crate::windows::saved::load(&file).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_window_that_fails_to_reopen_is_skipped_quietly() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = egui::Context::default();
    let file = crate::windows::saved::path(&dir.join("settings.json"));
    let (gone, good) = (SessionId::new(), SessionId::new());
    let (missing, present) = (dir.join("missing.rs"), dir.join("present.rs"));
    crate::windows::saved::save(
        &file,
        &[
            Saved::Session(gone),
            Saved::File(missing.clone()),
            Saved::Session(good),
            Saved::File(present.clone()),
        ],
    )
    .unwrap();
    let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
    app.restore_windows(file);
    let event = |id, kind| {
        UiMsg::App(Box::new(AppEvent {
            session_id: Some(id),
            kind,
        }))
    };
    app.on_msg(event(gone, AppEventKind::Error("not found".into())));
    app.on_msg(UiMsg::FileOpened {
        path: missing,
        content: Err("No such file".into()),
    });
    app.on_msg(UiMsg::FileOpened {
        path: present.clone(),
        content: Ok(Box::new(
            editor::FileContent::Text("fn main() {}".into()).into(),
        )),
    });
    // Only the failed ones went, with no error shown; the rest kept their place.
    assert!(app.errors.current().is_none());
    let editor = app.editors.find_path(&present).expect("editor opened");
    assert_eq!(
        app.open_windows,
        vec![WindowKind::Session(good), WindowKind::Editor(editor)]
    );
    // An error for a session that was not being restored is reported as usual.
    app.on_msg(event(SessionId::new(), AppEventKind::Error("other".into())));
    assert!(app.errors.current().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn opening_or_closing_a_window_retiles_and_clears_maximize() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = egui::Context::default();
    let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
    let (a, b, c) = (
        WindowKind::Session(SessionId::new()),
        WindowKind::Session(SessionId::new()),
        WindowKind::Session(SessionId::new()),
    );
    app.add_window(a);
    app.maximized = Some(a);
    app.tiling.auto = false;
    app.add_window(b);
    assert!(app.maximized.is_none() && app.tiling.auto);
    app.tiling.auto = false;
    app.add_window(b);
    assert!(!app.tiling.auto, "an already open window changes nothing");
    app.add_window(c);
    assert!(app.tiling.auto);
    app.tiling.auto = false;
    app.drop_window(b);
    assert!(app.tiling.auto && app.open_windows == vec![a, c]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn renaming_updates_the_window_and_card_and_sends_one_command() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = test_app(&rt);
    let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
    app.cmd_tx = tx;
    let mut session = new_session_row();
    session.title = "old".into();
    let id = session.id;
    app.insert_vm(session, Vec::new());

    app.rename_session(id, "  new name ".into());
    assert_eq!(app.sessions[&id].session.title, "new name");
    match cmds.try_recv() {
        Ok(ManagerCmd::Rename { session_id, title }) => {
            assert_eq!((session_id, title.as_str()), (id, "new name"));
        }
        _ => panic!("expected Rename"),
    }
    // Unchanged and empty names send nothing.
    app.rename_session(id, "new name".into());
    app.rename_session(id, "   ".into());
    assert!(cmds.try_recv().is_err());
    assert_eq!(app.sessions[&id].session.title, "new name");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn drop_target_prefers_the_window_under_the_pointer() {
    let (a, b) = (SessionId::new(), SessionId::new());
    let rect = |x: f32| egui::Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(100.0, 100.0));
    let rects = [(a, rect(0.0)), (b, rect(100.0))];
    assert_eq!(
        drop_target(Some(egui::pos2(150.0, 5.0)), &rects, Some(a)),
        Some(b)
    );
    assert_eq!(
        drop_target(Some(egui::pos2(500.0, 5.0)), &rects, Some(a)),
        Some(a)
    );
    assert_eq!(drop_target(None, &rects, Some(b)), Some(b));
    assert_eq!(drop_target(None, &rects, None), None);
}

#[test]
fn closing_the_window_waits_for_shutdown_without_panicking() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = test_app(&rt);
    // `for_test` drops the manager's end, which would skip the wait entirely.
    let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
    app.cmd_tx = tx;
    rt.spawn(async move {
        if let Some(ManagerCmd::ShutdownAll(done)) = cmds.recv().await {
            let _ = done.send(());
        }
    });
    let started = Instant::now();
    eframe::App::on_exit(&mut app);
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "did not wait for the ack"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_close_waits_behind_the_overlay_until_the_sessions_end() {
    use egui::ViewportCommand::{CancelClose, Close};
    let rt = tokio::runtime::Runtime::new().unwrap();
    // A hidden window is updated but never drawn, and has to close all the same.
    for drawn in [true, false] {
        let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        assert!(quit_frame(&mut app, &ctx, drawn, true).contains(&CancelClose));
        let done = loop {
            match cmds.try_recv() {
                Ok(ManagerCmd::ShutdownAll(done)) => break done,
                Ok(_) => {}
                Err(e) => panic!("no shutdown was asked for: {e}"),
            }
        };
        // Still ending: the window stays, also when asked to close again.
        for close_requested in [false, true, false] {
            let sent = quit_frame(&mut app, &ctx, drawn, close_requested);
            assert!(!sent.contains(&Close), "{sent:?}");
            assert_eq!(sent.contains(&CancelClose), close_requested);
        }
        done.send(()).unwrap();
        let started = Instant::now();
        while !quit_frame(&mut app, &ctx, drawn, false).contains(&Close) {
            assert!(started.elapsed() < Duration::from_secs(4), "never closed");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!quit_frame(&mut app, &ctx, drawn, true).contains(&CancelClose));
        // The wait is over, so `on_exit` asks for no second one.
        while cmds.try_recv().is_ok() {}
        eframe::App::on_exit(&mut app);
        assert!(cmds.try_recv().is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_file_gets_its_window_before_it_is_read_and_cannot_be_saved_until_then() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = test_app(&rt);
    let path = dir.join("note.md");
    std::fs::write(&path, "kept").unwrap();
    app.open_path(path.clone());
    let id = app.editors.find_path(&path).expect("a window at once");
    assert!(app.editors.map[&id].loading);
    assert_eq!(app.focused, Some(WindowKind::Editor(id)));
    // Saving now would write the empty window over the file.
    app.save_editor(id, false, false);
    assert!(!app.editors.map[&id].busy);
    pump(&mut app);
    let vm = &app.editors.map[&id];
    assert!(!vm.loading && vm.text == "kept");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept");
    // Closed while it is read: the result opens nothing.
    app.request_close_editor(id);
    app.open_path(path.clone());
    let id = app.editors.find_path(&path).unwrap();
    app.request_close_editor(id);
    pump(&mut app);
    assert!(app.editors.map.is_empty() && app.open_windows.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dirty_close_asks_and_each_choice_acts() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = test_app(&rt);
    let path = dir.join("a.md");
    let make = |app: &mut App, dirty: bool| {
        let id = app.editors.create(Some(path.clone()), "x".into());
        app.editors.map.get_mut(&id).unwrap().dirty = dirty;
        app.focus(WindowKind::Editor(id));
        id
    };
    // Clean: closes at once.
    let id = make(&mut app, false);
    app.request_close_editor(id);
    assert!(app.editors.map.is_empty() && app.open_windows.is_empty());
    // Dirty: asks; Cancel keeps it.
    let id = make(&mut app, true);
    app.request_close_editor(id);
    assert_eq!(app.editors.pending_close, Some(id));
    app.resolve_close(id, CloseChoice::Cancel);
    assert!(app.editors.pending_close.is_none() && app.editors.map.contains_key(&id));
    // Don't Save: closes without writing.
    app.request_close_editor(id);
    app.resolve_close(id, CloseChoice::DontSave);
    assert!(app.editors.map.is_empty() && !path.exists());
    // Save: writes, then closes.
    let id = make(&mut app, true);
    app.request_close_editor(id);
    app.resolve_close(id, CloseChoice::Save);
    pump(&mut app);
    assert!(app.editors.map.is_empty() && app.open_windows.is_empty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "x");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dirty_close_modal_draws_for_the_pending_editor() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (mut app, dir) = test_app(&rt);
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let id = app.editors.create(None, "x".into());
    app.editors.map.get_mut(&id).unwrap().dirty = true;
    app.focus(WindowKind::Editor(id));
    app.request_close_editor(id);
    for _ in 0..3 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };
        ctx.run_pass(input, |ctx| app.editor_modal(ctx))
            .drop_without_applying_deltas();
    }
    assert_eq!(app.editors.pending_close, Some(id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_editor_ignores_image_windows() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = test_app(&rt);
    let path = dir.join("shot.png");
    let original = b"original-bytes";
    std::fs::write(&path, original).unwrap();
    let pixels = egui::ColorImage::filled([8, 8], egui::Color32::RED);
    let id = app.editors.create_image(path.clone(), pixels);
    app.focus(WindowKind::Editor(id));
    app.save_editor(id, false, false);
    assert!(!app.editors.map[&id].busy);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_window_restore_waits_for_a_pending_provider_when_none_is_usable_yet() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = two_provider_app(&rt);
    let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
    app.cmd_tx = tx;
    let (claude, agy) = (ProviderId::Claude, ProviderId::Antigravity);
    fail(&mut app, claude, ProviderError::NotInstalled);
    app.home.pending.insert(agy);
    let file = dir.join("windows.json");
    app.restore_windows(file.clone());
    assert_eq!(app.deferred_restore, Some(file.clone()));
    assert!(app.windows_file.is_none());
    app.on_msg(UiMsg::Preflight(agy, Ok(())));
    assert!(app.deferred_restore.is_none());
    assert_eq!(app.windows_file, Some(file));
    assert!(matches!(cmds.try_recv(), Ok(ManagerCmd::ImportProvider(p)) if p == agy));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn startup_loading_hides_home_until_saved_restore_resolves() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = two_provider_app(&rt);
    let (claude, agy) = (ProviderId::Claude, ProviderId::Antigravity);
    fail(&mut app, claude, ProviderError::NotInstalled);
    app.home.pending.insert(agy);

    // With no saved windows, Home shows right away (no unnecessary loading screen).
    let empty_file = dir.join("empty.json");
    app.restore_windows(empty_file);
    assert!(!app.startup_loading());

    // With a saved session, startup_loading stays true until preflight finishes.
    let file = dir.join("windows.json");
    let saved_id = SessionId::new();
    crate::windows::saved::save(&file, &[Saved::Session(saved_id)]).unwrap();
    app.restore_windows(file.clone());
    assert!(app.startup_loading());

    // Preflight succeeds -> restores session -> switches to Workspace -> not loading.
    app.on_msg(UiMsg::Preflight(agy, Ok(())));
    assert!(app.view == View::Workspace);
    assert!(!app.startup_loading());

    // If all preflights fail instead, startup_loading clears so Home is never stuck.
    let (mut app2, dir2) = two_provider_app(&rt);
    fail(&mut app2, claude, ProviderError::NotInstalled);
    app2.home.pending.insert(agy);
    let file2 = dir2.join("windows.json");
    crate::windows::saved::save(&file2, &[Saved::Session(saved_id)]).unwrap();
    app2.restore_windows(file2);
    assert!(app2.startup_loading());
    app2.on_msg(UiMsg::Preflight(agy, Err(ProviderError::NotInstalled)));
    assert!(!app2.startup_loading());

    // Folder-launch failure clears opening_initial_workspace.
    let (mut app3, dir3) = two_provider_app(&rt);
    app3.opening_initial_workspace = true;
    assert!(app3.startup_loading());
    app3.on_msg(UiMsg::OpenWorkspaceFailed);
    assert!(!app3.startup_loading());

    // Folder launch with pending preflights stays loading until preflights finish/fail.
    fail(&mut app3, claude, ProviderError::NotInstalled);
    app3.home.pending.insert(agy);
    let ws = Workspace {
        id: WorkspaceId::new(),
        root_path: dir3.clone(),
        display_name: "w".into(),
        last_opened_at: OffsetDateTime::now_utc(),
        is_open: true,
    };
    app3.on_msg(UiMsg::OpenWorkspace(1, ws.id, vec![ws]));
    assert!(app3.startup_loading());
    app3.on_msg(UiMsg::Preflight(agy, Err(ProviderError::NotInstalled)));
    assert!(!app3.startup_loading());

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
    let _ = std::fs::remove_dir_all(&dir3);
}

#[test]
fn the_guide_stays_closed_when_any_session_is_stored() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = two_provider_app(&rt);
    let (tx, _cmds) = tokio::sync::mpsc::unbounded_channel();
    app.cmd_tx = tx;
    let ws = WorkspaceId::new();
    app.writer
        .send(WriteOp::UpsertWorkspace(Workspace {
            id: ws,
            root_path: dir.clone(),
            display_name: "w".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: false,
        }))
        .unwrap();
    stored(
        &app,
        ws,
        ProviderId::Claude,
        "opus",
        xade_core::Effort::High,
    );
    assert!(!import_done_reports_no_sessions(&mut app));
    assert!(app.guide.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn promoting_a_single_session_opens_the_multi_window_and_closes_the_single_window() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = two_provider_app(&rt);
    let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
    app.cmd_tx = tx;
    let ws = WorkspaceId::new();
    app.home.workspaces = vec![Workspace {
        id: ws,
        root_path: dir.clone(),
        display_name: "w".into(),
        last_opened_at: OffsetDateTime::now_utc(),
        is_open: true,
    }];
    let mut src = new_session_row();
    src.workspace_id = ws;
    src.title = "My Solo Chat".into();
    let src_id = src.id;
    app.insert_vm(src.clone(), Vec::new());

    // Opening the promote modal pre-fills the source session's model plus a second provider.
    app.open_promote_multi(src_id);
    let modal = app.multi_create.as_ref().expect("promote modal opens");
    assert_eq!(modal.source_session, Some(src_id));
    assert_eq!(modal.title, "My Solo Chat");
    assert_eq!(modal.rows.len(), 2);
    assert_eq!(modal.rows[0].provider_id, ProviderId::Claude);
    assert_eq!(modal.rows[1].provider_id, ProviderId::Antigravity);

    // MultiPromoted opens the MultiSession window and closes the original single window.
    let mid = MultiSessionId::new();
    let now = OffsetDateTime::now_utc();
    let multi = xade_core::MultiSession {
        id: mid,
        workspace_id: ws,
        title: "My Solo Chat".into(),
        preview_snippet: "reply".into(),
        created_at: now,
        updated_at: now,
        team_id: None,
    };
    let mut m1 = new_session_row();
    m1.workspace_id = ws;
    m1.multi_session_id = Some(mid);
    m1.agent_handle = Some("opus-1".into());
    let mut m2 = new_session_row();
    m2.workspace_id = ws;
    m2.provider_id = ProviderId::Antigravity;
    m2.multi_session_id = Some(mid);
    m2.agent_handle = Some("neon-1".into());
    let tm = xade_core::TeamMessage {
        id: uuid::Uuid::new_v4(),
        multi_session_id: mid,
        seq: 1,
        kind: TeamMessageKind::User {
            target: None,
            delivery: None,
        },
        content_text: "hello".into(),
        created_at: now,
    };
    app.on_app_event(AppEvent {
        session_id: None,
        kind: AppEventKind::MultiPromoted {
            source_session_id: src_id,
            multi,
            members: vec![(m1, Vec::new()), (m2, Vec::new())],
            team_messages: vec![tm],
        },
    });
    assert_eq!(app.open_windows, vec![WindowKind::MultiSession(mid)]);
    assert_eq!(app.focused, Some(WindowKind::MultiSession(mid)));
    assert!(app.view == View::Workspace);
    assert!(!app.sessions.contains_key(&src_id));
    assert!(matches!(
        cmds.try_recv(),
        Ok(ManagerCmd::Close { session_id }) if session_id == src_id
    ));
    let _ = std::fs::remove_dir_all(&dir);
}
