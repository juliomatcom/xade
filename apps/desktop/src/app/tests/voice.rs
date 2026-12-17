use std::sync::atomic::Ordering;
use std::sync::Mutex;

use super::*;
use crate::chat::composer::voice::{request, Phase, Request};
use crate::voice::capture::{CaptureDiag, FakeSource, TestStatus};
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
    app.layout.focused_pane = None;
    assert!(!app.voice_toggle_enabled(), "no session is focused");
    app.layout.add_tab(owner);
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

fn testing(app: &App) -> bool {
    app.voice.test.running
}

#[test]
fn the_microphone_test_shows_the_device_and_what_arrives_and_ends_with_the_dialog() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let source = FakeSource::speech().with_level(0.7);
    let cancelled = source.cancelled_flag();
    let (mut app, owner, ctx) = voice_app(&rt, source, FakeTranscriber::echo());
    app.open_voice_setup();
    assert!(app.voice.setup_open);
    assert_eq!(app.voice.default_input.as_deref(), Some("Fake Microphone"));

    app.start_mic_test();
    assert!(testing(&app) && app.voice.test.opening);
    // The composer's microphone is taken while the test runs, and Dictate does nothing.
    assert!(app.voice.hub.lock().testing);
    assert!(!app.voice_toggle_enabled());
    app.start_voice(owner);
    assert!(app.voice.idle());

    run_until(&mut app, &ctx, |a| a.voice.test.diag.is_some());
    let test = &app.voice.test;
    assert!(!test.opening && test.level > 0.5);
    let diag = test.diag.as_ref().unwrap();
    let device = diag.device.as_ref().unwrap();
    assert_eq!(
        (device.name.as_str(), device.rate, device.channels),
        ("Fake Microphone", 48_000, 2)
    );
    assert_eq!(diag.status(test.elapsed), TestStatus::Receiving);

    // Closing the dialog ends the test and lets the microphone go.
    app.voice.setup_open = false;
    app.poll_voice(&ctx);
    assert!(!testing(&app) && !app.voice.hub.lock().testing);
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while !cancelled.load(Ordering::Relaxed) && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(cancelled.load(Ordering::Relaxed));
    assert!(app.voice_toggle_enabled());
}

#[test]
fn the_microphone_test_reports_zeros_a_silent_device_and_a_failed_open() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let zeros = CaptureDiag {
        nonzero: false,
        ..CaptureDiag::fake()
    };
    let silent = CaptureDiag {
        callbacks: 0,
        nonzero: false,
        ..CaptureDiag::fake()
    };
    for (diag, expected) in [
        (zeros, TestStatus::OnlyZeros),
        (silent, TestStatus::NoCallbacks),
    ] {
        let source = FakeSource::speech()
            .with_diag(diag)
            .with_elapsed(Duration::from_secs(2));
        let (mut app, _owner, ctx) = voice_app(&rt, source, FakeTranscriber::echo());
        app.voice.setup_open = true;
        app.start_mic_test();
        run_until(&mut app, &ctx, |a| a.voice.test.diag.is_some());
        let test = &app.voice.test;
        assert_eq!(test.diag.as_ref().unwrap().status(test.elapsed), expected);
        app.shutdown_voice();
        assert!(!testing(&app));
    }

    // The factory has nothing the second time: the failure is shown and the lock released.
    let (mut app, _owner, ctx) = voice_app(&rt, FakeSource::speech(), FakeTranscriber::echo());
    app.voice.setup_open = true;
    app.start_mic_test();
    run_until(&mut app, &ctx, |a| a.voice.test.diag.is_some());
    app.stop_mic_test();
    app.start_mic_test();
    run_until(&mut app, &ctx, |a| !testing(a));
    assert_eq!(
        app.voice.test.error.as_deref(),
        Some(crate::i18n::t().voice.no_microphone)
    );
    assert!(!app.voice.hub.lock().testing);
}

#[test]
fn the_test_waits_while_a_recording_holds_the_microphone() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, owner, ctx) = voice_app(&rt, FakeSource::speech(), FakeTranscriber::echo());
    request(&ctx, Request::Start(owner));
    run_until(&mut app, &ctx, |a| {
        phase_is(a, |p| matches!(p, Phase::Recording { .. }))
    });
    app.start_mic_test();
    assert!(!testing(&app));
}

#[test]
fn no_signal_and_a_denied_microphone_say_what_to_do() {
    let v = &crate::i18n::t().voice;
    assert_eq!(
        crate::app::voice::voice_message(&VoiceError::NoSignal("USB Mic".into())),
        Some((v.no_signal)("USB Mic"))
    );
    assert!((v.no_signal)("USB Mic").contains("USB Mic"));
    assert!(v
        .mic_denied_mac
        .contains("tccutil reset Microphone com.github.juliomatcom.xade"));
    assert!(v.mic_denied_mac_terminal.contains("terminal"));
}

#[test]
fn an_app_bundle_is_told_apart_from_a_terminal_run() {
    use crate::app::voice::inside_app_bundle;
    use std::path::Path;
    assert!(inside_app_bundle(Path::new(
        "/Applications/Xade.app/Contents/MacOS/xade"
    )));
    assert!(!inside_app_bundle(Path::new(
        "/Users/me/xade/target/release/xade"
    )));
    assert!(!inside_app_bundle(Path::new(
        "/Applications/Xade.app/Contents/Resources/xade"
    )));
    assert!(!inside_app_bundle(Path::new("xade")));
}

/// The model table in one frame: where each preset's name starts, and the rows' cells.
fn painted_models(app: &mut App) -> Vec<(String, egui::Pos2)> {
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 800.0),
        )),
        ..Default::default()
    };
    let mut out = Vec::new();
    for _ in 0..2 {
        out.clear();
        let mut full = ctx.run_pass(input.clone(), |ctx| {
            egui::Area::new(egui::Id::unique("voice_body"))
                .show(ctx, |ui| crate::app::dialogs::voice::body(app, ui));
        });
        full.textures_delta.clear();
        fn walk(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                egui::epaint::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.pos)),
                egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        full.shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    }
    out
}

#[test]
fn the_model_names_share_a_left_edge_whether_downloaded_or_not() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (mut app, _dir) = test_app(&rt);
    let presets = &crate::voice::models::PRESETS;
    app.voice.engine = Some(crate::app::voice::EngineStatus {
        downloaded: vec![presets[0].id],
        ..Default::default()
    });
    let texts = painted_models(&mut app);
    let x_of = |label: &str| {
        texts
            .iter()
            .find(|(t, _)| t == label)
            .unwrap_or_else(|| panic!("{label:?} is painted"))
            .1
    };
    let first = x_of(presets[0].label);
    for p in &presets[1..] {
        assert!(
            (x_of(p.label).x - first.x).abs() < 0.5,
            "{} at {} vs {}",
            p.label,
            x_of(p.label).x,
            first.x
        );
    }
    // The rows stack, one under another.
    let ys: Vec<f32> = presets.iter().map(|p| x_of(p.label).y).collect();
    assert!(ys.windows(2).all(|w| w[0] < w[1]), "{ys:?}");
}
