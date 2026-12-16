use std::sync::atomic::Ordering;
use std::sync::Mutex;

use super::*;
use crate::chat::composer::voice::{request, Phase, Request};
use crate::voice::capture::FakeSource;
use crate::voice::{FakeTranscriber, VoiceError, VoiceFakes};

/// An app with one session, a microphone that hears `source` once and `transcriber` as the engine.
fn voice_app(
    rt: &tokio::runtime::Runtime,
    source: FakeSource,
    transcriber: FakeTranscriber,
) -> (App, WindowKind, egui::Context) {
    let (mut app, _dir) = test_app(rt);
    let ctx = app.bridge.ctx.clone();
    let session = new_session_row();
    let id = session.id;
    app.insert_vm(session, Vec::new());
    let source = Mutex::new(Some(source));
    app.voice.with_fakes(VoiceFakes {
        source: Arc::new(move || {
            source
                .lock()
                .unwrap()
                .take()
                .map(|s| Box::new(s) as Box<dyn crate::voice::capture::AudioSource>)
                .ok_or(VoiceError::NoMicrophone)
        }),
        transcriber: Arc::new(transcriber),
    });
    (app, WindowKind::Session(id), ctx)
}

/// Takes the composers' requests and folds in bridge messages until `done`.
fn run_until(app: &mut App, ctx: &egui::Context, done: impl Fn(&App) -> bool) {
    for _ in 0..500 {
        app.poll_voice(ctx);
        if done(app) {
            return;
        }
        if let Ok(msg) = app.events_rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(msg);
        }
    }
    panic!("voice input did not get there");
}

fn phase_is(app: &App, f: impl Fn(&Phase) -> bool) -> bool {
    f(&app.voice.hub.lock().phase)
}

fn input(app: &App, owner: WindowKind) -> String {
    app.sessions[&owner.session().unwrap()].input.clone()
}

#[test]
fn a_dictation_is_appended_to_the_composer_and_never_sent() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let transcriber = FakeTranscriber::new(Ok("the bug is here".into()));
    let (mut app, owner, ctx) = voice_app(&rt, FakeSource::speech(), transcriber);
    app.sessions
        .get_mut(&owner.session().unwrap())
        .unwrap()
        .input = "fix".into();
    request(&ctx, Request::Start(owner));
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Recording { .. }))
    });
    request(&ctx, Request::Stop);
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Idle))
    });
    assert_eq!(input(&app, owner), "fix the bug is here");
    assert!(app.sessions[&owner.session().unwrap()].focus_input);
    assert!(app.voice.hub.lock().retry.is_none());
}

#[test]
fn discarding_a_recording_releases_the_microphone_and_adds_nothing() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let source = FakeSource::speech();
    let cancelled = source.cancelled_flag();
    let (mut app, owner, ctx) = voice_app(&rt, source, FakeTranscriber::echo());
    request(&ctx, Request::Start(owner));
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Recording { .. }))
    });
    request(&ctx, Request::Cancel);
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Idle)) && cancelled.load(Ordering::Relaxed)
    });
    assert_eq!(input(&app, owner), "");
}

#[test]
fn a_silent_recording_says_nothing_was_heard() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, owner, ctx) = voice_app(&rt, FakeSource::silence(), FakeTranscriber::echo());
    request(&ctx, Request::Start(owner));
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Recording { .. }))
    });
    request(&ctx, Request::Stop);
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Idle)) && a.warning_text().is_some()
    });
    assert_eq!(
        app.warning_text(),
        Some(crate::i18n::t().voice.nothing_heard)
    );
    assert_eq!(input(&app, owner), "");
}

#[test]
fn a_failed_transcription_keeps_the_recording_for_retry() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let failing = FakeTranscriber::new(Err(VoiceError::Transcribe("boom".into())));
    let (mut app, owner, ctx) = voice_app(&rt, FakeSource::speech(), failing);
    request(&ctx, Request::Start(owner));
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Recording { .. }))
    });
    request(&ctx, Request::Stop);
    run_until(&mut app, &ctx, |a| a.voice.hub.lock().retry == Some(owner));
    assert!(app.warning_text().unwrap().contains("boom"));
    assert_eq!(input(&app, owner), "");
    // The engine works the second time: Retry transcribes the same audio.
    app.voice
        .worker
        .set_transcriber(Arc::new(FakeTranscriber::new(Ok("second try".into()))));
    request(&ctx, Request::Retry(owner));
    run_until(&mut app, &ctx, |a| !input(a, owner).is_empty());
    assert_eq!(input(&app, owner), "second try");
    assert!(app.voice.hub.lock().retry.is_none());
    assert!(app.voice.last.is_none());
}

#[test]
fn cancelling_a_transcription_drops_its_text_and_a_closed_window_takes_it_along() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let slow = FakeTranscriber::new(Ok("late".into())).with_delay(Duration::from_millis(300));
    let (mut app, owner, ctx) = voice_app(&rt, FakeSource::speech(), slow);
    request(&ctx, Request::Start(owner));
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Recording { .. }))
    });
    request(&ctx, Request::Stop);
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Converting(_)))
    });
    request(&ctx, Request::Cancel);
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Idle))
    });
    std::thread::sleep(Duration::from_millis(400));
    while let Ok(msg) = app.events_rx.try_recv() {
        app.on_msg(msg);
    }
    assert_eq!(input(&app, owner), "", "a cancelled run adds nothing");

    // The window closes mid-transcription: the microphone frees and nothing is inserted.
    app.voice.worker.cancel_owner(OWNER_FOR_TESTS);
    app.sessions.remove(&owner.session().unwrap());
    app.voice.hub.lock().phase = Phase::Converting(owner);
    app.poll_voice(&ctx);
    assert!(phase_is(&app, |p| matches!(p, Phase::Idle)));
}

#[test]
fn a_missing_engine_opens_the_setup_instead_of_recording() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, owner, ctx) = voice_app(&rt, FakeSource::speech(), FakeTranscriber::echo());
    app.voice.engine = Some(Default::default());
    request(&ctx, Request::Start(owner));
    app.poll_voice(&ctx);
    assert!(app.voice.setup_open);
    assert!(phase_is(&app, |p| matches!(p, Phase::Idle)));
}

#[test]
fn the_shortcut_starts_in_the_focused_session_and_stops_a_recording() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, owner, ctx) = voice_app(&rt, FakeSource::speech(), FakeTranscriber::echo());
    app.focused = None;
    assert!(!app.voice_toggle_enabled(), "no session is focused");
    app.focused = Some(owner);
    assert!(app.voice_toggle_enabled());
    app.toggle_voice();
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Recording { .. }))
    });
    assert!(app.voice_toggle_enabled());
    app.toggle_voice();
    assert!(phase_is(&app, |p| matches!(p, Phase::Converting(_))));
}

const OWNER_FOR_TESTS: &str = "desktop";

#[test]
fn every_error_reads_in_the_interface_language_and_a_missing_engine_opens_the_setup() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, _owner, _ctx) = voice_app(&rt, FakeSource::speech(), FakeTranscriber::echo());
    let v = &crate::i18n::t().voice;
    let cases = [
        (VoiceError::SilentAudio, v.nothing_heard.to_string()),
        (VoiceError::NoMicrophone, v.no_microphone.to_string()),
        (VoiceError::Busy, v.busy.to_string()),
        (
            VoiceError::Capture("device lost".into()),
            (v.capture_failed)("device lost"),
        ),
        (
            VoiceError::Transcribe("whisper-cli failed: x".into()),
            (v.transcribe_failed)("whisper-cli failed: x"),
        ),
    ];
    for (error, expected) in cases {
        app.voice_error(&error);
        assert_eq!(app.warning_text(), Some(expected.as_str()), "{error:?}");
    }
    assert!(!app.voice.setup_open);
    app.voice_error(&VoiceError::NoModel);
    assert!(app.voice.setup_open);
}
