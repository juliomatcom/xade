use super::*;

#[test]
fn a_snapshot_turn_is_xades_own_until_it_is_deleted() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = test_app(&rt);
    let throwaway = |active| AppEvent {
        session_id: None,
        kind: AppEventKind::Throwaway {
            provider_session_id: "psid-1".into(),
            active,
        },
    };
    assert!(!app.live_provider_ids().contains("psid-1"));
    app.on_app_event(throwaway(true));
    assert!(app.live_provider_ids().contains("psid-1"));
    // A poll that lists it (a child of Xade) is no change in what runs elsewhere.
    let entry = RunningSession {
        provider_session_id: "psid-1".into(),
        state: xade_core::RunState::Busy,
        location: "SDK".into(),
        pid: 1,
    };
    app.on_running(Vec::new(), Vec::new());
    app.on_running(vec![entry], Vec::new());
    assert!(app.running.is_empty() && !app.running_import_due);
    app.on_app_event(throwaway(false));
    assert!(!app.live_provider_ids().contains("psid-1"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn multi_events_only_scroll_to_end_on_user_prompts() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = two_provider_app(&rt);
    let now = OffsetDateTime::now_utc();
    let ws = WorkspaceId::new();
    let multi_id = MultiSessionId::new();
    let member_id = SessionId::new();
    let multi = xade_core::MultiSession {
        id: multi_id,
        workspace_id: ws,
        title: "t".into(),
        preview_snippet: String::new(),
        created_at: now,
        updated_at: now,
        team_id: None,
    };
    let mut member = crate::chat::composer::test_support::vm(String::new()).session;
    member.id = member_id;
    member.workspace_id = ws;
    member.multi_session_id = Some(multi_id);
    member.agent_handle = Some("opus-1".into());
    app.insert_multi_vm(multi, vec![(member, Vec::new())], Vec::new());

    // Broadcast on Team feed leaves `scroll_to_end` off.
    app.on_app_event(AppEvent {
        session_id: None,
        kind: AppEventKind::MultiTeamMessage {
            multi_id,
            message: xade_core::TeamMessage {
                id: uuid::Uuid::new_v4(),
                multi_session_id: multi_id,
                seq: 1,
                kind: TeamMessageKind::Broadcast {
                    sender_handle: "opus-1".into(),
                    sender_provider: ProviderId::Claude,
                },
                content_text: "status update".into(),
                created_at: now,
            },
        },
    });
    assert!(!app.multi_sessions[&multi_id].scroll_to_end);

    // User prompt (To: All or `#handle:`) arms `scroll_to_end` on Team feed.
    for target in [None, Some("opus-1".to_string())] {
        app.multi_sessions.get_mut(&multi_id).unwrap().scroll_to_end = false;
        app.on_app_event(AppEvent {
            session_id: None,
            kind: AppEventKind::MultiTeamMessage {
                multi_id,
                message: xade_core::TeamMessage {
                    id: uuid::Uuid::new_v4(),
                    multi_session_id: multi_id,
                    seq: 2,
                    kind: TeamMessageKind::User {
                        target,
                        delivery: None,
                    },
                    content_text: "hi".into(),
                    created_at: now,
                },
            },
        });
        assert!(app.multi_sessions[&multi_id].scroll_to_end);
    }

    // Model-to-model broadcast delivered to a member does not yank a scrolled-up member tab.
    let mut bcast = new_message(
        &app.sessions[&member_id],
        Role::User,
        "from peer".into(),
        None,
    );
    bcast.sender_handle = Some("sonnet-1".into());
    app.on_app_event(AppEvent {
        session_id: Some(member_id),
        kind: AppEventKind::MemberMessage(bcast),
    });
    assert!(!app.sessions[&member_id].scroll_to_end);

    // Human user prompt delivered to a member arms `scroll_to_end`.
    let user_msg = new_message(&app.sessions[&member_id], Role::User, "hi".into(), None);
    app.on_app_event(AppEvent {
        session_id: Some(member_id),
        kind: AppEventKind::MemberMessage(user_msg),
    });
    assert!(app.sessions[&member_id].scroll_to_end);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_status_shows_until_output_starts_and_never_outlives_the_turn() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = test_app(&rt);
    let sid = SessionId::new();
    let mut session = crate::chat::composer::test_support::vm(String::new()).session;
    session.id = sid;
    let vm = app.build_session_vm(session, Vec::new(), SessionStatus::Streaming);
    app.sessions.insert(sid, vm);
    let text = |app: &App| app.sessions[&sid].status_text.clone();
    let status = |app: &mut App, t: &str| {
        app.on_provider_event(sid, ProviderEvent::Status(t.into()));
    };

    status(&mut app, "Reading prompt 8.2k / 9.6k tokens\u{2026}");
    assert_eq!(
        text(&app).as_deref(),
        Some("Reading prompt 8.2k / 9.6k tokens\u{2026}")
    );
    // The newest wins; an empty one clears.
    status(&mut app, "Loading Inkling\u{2026}");
    assert_eq!(text(&app).as_deref(), Some("Loading Inkling\u{2026}"));
    status(&mut app, "");
    assert_eq!(text(&app), None);

    // The first output of any kind ends it.
    let outputs = [
        ProviderEvent::TextDelta("hi".into()),
        ProviderEvent::ThinkingProgress {
            estimated_tokens: 5,
        },
        ProviderEvent::AssistantText { text: "hi".into() },
        ProviderEvent::ToolUse {
            tool_use_id: "t".into(),
            name: "read".into(),
            input_json: "{}".into(),
        },
        ProviderEvent::PermissionRequest {
            request_id: "r".into(),
            tool_use_id: "t".into(),
            tool_name: "bash".into(),
            input_json: "{}".into(),
        },
        ProviderEvent::Error("boom".into()),
        ProviderEvent::Exited { code: None },
    ];
    for ev in outputs {
        status(&mut app, "Reading prompt 1.0k / 2.0k tokens\u{2026}");
        assert!(text(&app).is_some());
        app.on_provider_event(sid, ev.clone());
        assert_eq!(text(&app), None, "{ev:?}");
    }
    // Thinking and a status are separate: the thinking estimate stays after a status clears.
    app.on_provider_event(
        sid,
        ProviderEvent::ThinkingProgress {
            estimated_tokens: 7,
        },
    );
    assert_eq!(app.sessions[&sid].thinking_tokens, Some(7));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn steering_keeps_in_flight_assistant_text_above_the_steered_prompt() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = test_app(&rt);
    let sid = SessionId::new();
    let mut session = crate::chat::composer::test_support::vm(String::new()).session;
    session.id = sid;
    let vm = app.build_session_vm(session, Vec::new(), SessionStatus::Streaming);
    app.sessions.insert(sid, vm);

    // Assistant streams partial text.
    app.on_provider_event(sid, ProviderEvent::TextDelta("before steer".into()));
    assert_eq!(app.sessions[&sid].live_text, "before steer");

    // User steers while `live_text` is non-empty: assistant text moves above the steer.
    push_user_message(
        app.sessions.get_mut(&sid).unwrap(),
        "my steer".into(),
        Some(Delivery::Steered),
    );
    assert!(app.sessions[&sid].live_text.is_empty());
    assert_eq!(app.sessions[&sid].messages.len(), 2);
    assert_eq!(app.sessions[&sid].messages[0].role, Role::Assistant);
    assert_eq!(app.sessions[&sid].messages[0].content_text, "before steer");
    assert_eq!(app.sessions[&sid].messages[1].role, Role::User);
    assert_eq!(app.sessions[&sid].messages[1].content_text, "my steer");

    // Finalizing AssistantText (even with one trailing token) updates in place without duplicating.
    app.on_provider_event(
        sid,
        ProviderEvent::AssistantText {
            text: "before steer!".into(),
        },
    );
    assert_eq!(app.sessions[&sid].messages.len(), 2);
    assert_eq!(app.sessions[&sid].messages[0].content_text, "before steer!");

    // Subsequent reply to the steer appends below the steered user message.
    app.on_provider_event(sid, ProviderEvent::TextDelta("after steer".into()));
    app.on_provider_event(
        sid,
        ProviderEvent::AssistantText {
            text: "after steer".into(),
        },
    );
    let summary: Vec<(Role, &str)> = app.sessions[&sid]
        .messages
        .iter()
        .map(|m| (m.role, m.content_text.as_str()))
        .collect();
    assert_eq!(
        summary,
        vec![
            (Role::Assistant, "before steer!"),
            (Role::User, "my steer"),
            (Role::Assistant, "after steer"),
        ]
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pasted_image_counts_while_in_flight_and_never_underflows() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = test_app(&rt);
    let sid = SessionId::new();
    let mut session = crate::chat::composer::test_support::vm(String::new()).session;
    session.id = sid;
    let vm = app.build_session_vm(session, Vec::new(), SessionStatus::Idle);
    app.sessions.insert(sid, vm);

    let multi_id = xade_core::MultiSessionId::new();
    let now = time::OffsetDateTime::now_utc();
    let multi = xade_core::MultiSession {
        id: multi_id,
        workspace_id: xade_core::WorkspaceId::new(),
        title: "t".into(),
        preview_snippet: String::new(),
        created_at: now,
        updated_at: now,
        team_id: None,
    };
    app.insert_multi_vm(multi, Vec::new(), Vec::new());

    let (one, two) = (dir.join("pasted.png"), dir.join("pasted2.png"));
    std::fs::write(&one, "").unwrap();
    std::fs::write(&two, "").unwrap();
    let image = std::sync::Arc::new(egui::ColorImage::filled([2, 2], egui::Color32::RED));
    app.attach_image_for(WindowKind::Session(sid), image.clone());
    app.attach_image_for(WindowKind::Session(sid), image.clone());
    app.attach_image_for(WindowKind::MultiSession(multi_id), image);
    assert_eq!(app.sessions[&sid].attaching, 2);
    assert_eq!(app.multi_sessions[&multi_id].attaching, 1);

    let session_msg = |result| UiMsg::ImageAttached {
        target: WindowKind::Session(sid),
        result,
    };
    app.on_msg(session_msg(Ok(one.clone())));
    assert_eq!(app.sessions[&sid].attaching, 1);
    assert!(app.sessions[&sid].input.contains("pasted.png"));
    app.on_msg(session_msg(Err("disk full".into())));
    assert_eq!(app.sessions[&sid].attaching, 0);
    assert!(app.sessions[&sid]
        .attach_note
        .as_ref()
        .is_some_and(|(m, _)| m == "disk full"));
    app.on_msg(session_msg(Err("stray".into())));
    assert_eq!(app.sessions[&sid].attaching, 0, "no underflow");

    let multi_msg = |result| UiMsg::ImageAttached {
        target: WindowKind::MultiSession(multi_id),
        result,
    };
    app.on_msg(multi_msg(Err("nope".into())));
    assert_eq!(app.multi_sessions[&multi_id].attaching, 0);
    assert!(app.multi_sessions[&multi_id].attach_note.is_some());
    app.on_msg(multi_msg(Ok(two.clone())));
    assert_eq!(app.multi_sessions[&multi_id].attaching, 0, "no underflow");
    assert!(app.multi_sessions[&multi_id].input.contains("pasted2.png"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_review_shows_while_it_runs_lands_in_the_chat_and_never_touches_the_draft() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, dir) = test_app(&rt);
    let session = new_session_row();
    let id = session.id;
    app.insert_vm(session, Vec::new());
    let event = |kind| AppEvent {
        session_id: Some(id),
        kind,
    };
    let review = |text: &str| xade_core::Message {
        id: uuid::Uuid::new_v4(),
        session_id: id,
        seq: 0,
        role: xade_core::Role::Assistant,
        content_text: text.into(),
        thinking_text: None,
        tool_name: Some(xade_runtime::DIFF_REVIEW_TOOL.into()),
        tool_use_id: None,
        tool_payload_json: None,
        is_error: false,
        created_at: OffsetDateTime::now_utc(),
        provider_id: Some(ProviderId::Codex),
        sender_handle: None,
    };

    app.on_app_event(event(AppEventKind::DiffReviewStarted {
        reviewer: ProviderId::Codex,
    }));
    assert_eq!(app.sessions[&id].review_running, Some(ProviderId::Codex));

    // Ready: the review joins the chat; its suggested prompt waits there, not in the box.
    app.on_app_event(event(AppEventKind::DiffReviewReady {
        reviewer: ProviderId::Codex,
        message: review("Bug."),
        suggested_prompt: Some("Fix the bug.".into()),
    }));
    let vm = &app.sessions[&id];
    assert_eq!(vm.review_running, None);
    assert_eq!(vm.messages.last().unwrap().content_text, "Bug.");
    assert_eq!(vm.input, "");

    // A draft is never touched.
    app.sessions.get_mut(&id).unwrap().input = "my own words".into();
    app.on_app_event(event(AppEventKind::DiffReviewReady {
        reviewer: ProviderId::Codex,
        message: review("Another."),
        suggested_prompt: Some("Do other.".into()),
    }));
    assert_eq!(app.sessions[&id].input, "my own words");
    assert_eq!(app.sessions[&id].messages.len(), 2);

    // A failure ends it and says why; one the user asked for (Stop) is silent.
    app.on_app_event(event(AppEventKind::DiffReviewStarted {
        reviewer: ProviderId::Codex,
    }));
    app.on_app_event(event(AppEventKind::DiffReviewFailed {
        reviewer: ProviderId::Codex,
        message: "Could not review the changes: x.".into(),
        is_warning: false,
    }));
    assert_eq!(app.sessions[&id].review_running, None);
    assert_eq!(app.errors.pending(), 1);
    // An expected non-error (e.g. no uncommitted changes) warns quietly instead of reporting an error.
    app.on_app_event(event(AppEventKind::DiffReviewStarted {
        reviewer: ProviderId::Codex,
    }));
    app.on_app_event(event(AppEventKind::DiffReviewFailed {
        reviewer: ProviderId::Codex,
        message: "Could not review the changes: there are no uncommitted changes.".into(),
        is_warning: true,
    }));
    assert_eq!(app.sessions[&id].review_running, None);
    assert_eq!(app.errors.pending(), 1, "warning does not open an error");
    app.on_app_event(event(AppEventKind::DiffReviewStarted {
        reviewer: ProviderId::Codex,
    }));
    app.sessions.get_mut(&id).unwrap().review_cancelling = true;
    app.on_app_event(event(AppEventKind::DiffReviewFailed {
        reviewer: ProviderId::Codex,
        message: "The review was cancelled.".into(),
        is_warning: false,
    }));
    assert_eq!(app.sessions[&id].review_running, None);
    assert!(!app.sessions[&id].review_cancelling);
    assert_eq!(app.errors.pending(), 1, "no new error");
    // The session's window is gone: nobody to tell.
    app.on_app_event(AppEvent {
        session_id: Some(SessionId::new()),
        kind: AppEventKind::DiffReviewFailed {
            reviewer: ProviderId::Codex,
            message: "The session ended before the review could be added.".into(),
            is_warning: false,
        },
    });
    assert_eq!(app.errors.pending(), 1, "still no new error");
    let _ = std::fs::remove_dir_all(dir);
}
