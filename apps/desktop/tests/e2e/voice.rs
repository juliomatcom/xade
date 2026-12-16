//! Voice input in the composer: the microphone where Send would be, the recording row, the text
//! landing in the chat box (never sent by itself), cancel, Retry and the setup dialog. A fake
//! microphone and transcriber stand in for the hardware and `whisper-cli`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use xade::icons;
use xade::voice::capture::{AudioSource, CaptureDiag, FakeSource};
use xade::voice::{FakeTranscriber, Transcriber, VoiceError, VoiceFakes};

use crate::support::Xade;

const SIZE: [f32; 2] = [1280.0, 800.0];

fn words() -> &'static xade::i18n::voice::Strings {
    &xade::i18n::EN.voice
}

/// The microphone hears one second of speech each time; the flags tell which recordings were
/// given up (cancelled) rather than stopped.
fn fakes(
    transcriber: impl Transcriber + 'static,
) -> (VoiceFakes, Arc<Mutex<Vec<Arc<AtomicBool>>>>) {
    let flags: Arc<Mutex<Vec<Arc<AtomicBool>>>> = Arc::default();
    let seen = flags.clone();
    let fakes = VoiceFakes {
        source: Arc::new(move || {
            let source = FakeSource::speech();
            seen.lock().unwrap().push(source.cancelled_flag());
            Ok(Box::new(source) as Box<dyn AudioSource>)
        }),
        transcriber: Arc::new(transcriber),
    };
    (fakes, flags)
}

/// A click, then the frames that follow; a recording repaints forever, so they never settle.
fn click(x: &mut Xade, label: &str) {
    x.ui.get_by_label(label).click();
    x.ui.run_ok();
}

fn has(x: &Xade, label: &str) -> bool {
    x.ui.query_by_label(label).is_some()
}

fn empty_the_box(x: &mut Xade) {
    x.press(Modifiers::COMMAND, Key::A);
    x.press(Modifiers::NONE, Key::Backspace);
}

/// The microphone shows in an empty chat box and gives way to Send as soon as there is text; with
/// no `whisper-cli` set up, it opens the setup dialog instead of recording.
#[test]
fn the_microphone_shares_a_slot_with_send_and_opens_the_setup_when_nothing_is_installed() {
    let w = words();
    let mut x = Xade::start(&[], SIZE);
    assert!(has(&x, w.mic_tip), "the microphone in an empty chat box");

    x.write("hello");
    assert!(has(&x, xade::i18n::EN.chat.composer_send));
    assert!(!has(&x, w.mic_tip), "Send replaces the microphone");

    empty_the_box(&mut x);
    x.wait_for("the microphone back", |ui| {
        ui.query_by_label(w.mic_tip).is_some()
    });

    click(&mut x, w.mic_tip);
    x.wait_for("the setup dialog", |ui| {
        ui.query_by_label(&icons::with(icons::MIC, w.setup_title))
            .is_some()
    });
    assert!(has(&x, w.local_note), "it says nothing leaves the device");
    assert!(
        !has(&x, w.stop_tip),
        "no recording started: nothing is installed"
    );
}

/// Mic, then Stop: the words land in the chat box and wait there; Send is what sends them.
#[test]
fn a_dictation_lands_in_the_chat_box_and_is_sent_only_when_asked() {
    let w = words();
    let (fakes, _) = fakes(FakeTranscriber::new(Ok("fix the login bug".into())));
    let mut x = Xade::start_with_voice(SIZE, fakes);

    click(&mut x, w.mic_tip);
    x.wait_for("the recording row", |ui| {
        ui.query_by_label(w.stop_tip).is_some()
    });
    assert!(has(&x, w.discard_tip), "× discards the recording");
    assert!(!has(&x, w.mic_tip), "no microphone while recording");
    assert!(
        !has(&x, xade::i18n::EN.chat.composer_send),
        "no Send while recording"
    );

    click(&mut x, w.stop_tip);
    x.wait_for("the transcribed text", |ui| {
        ui.query_by_label(xade::i18n::EN.chat.composer_send)
            .is_some()
    });
    x.settle();
    assert_eq!(x.draft(), "fix the login bug");
    assert!(x.prompts().is_empty(), "nothing is sent by itself");

    click(&mut x, xade::i18n::EN.chat.composer_send);
    x.wait_for("the model's reply", |ui| {
        ui.query_by_label("Echo with rich output note: fix the login bug")
            .is_some()
    });
}

/// A turn under way does not take the microphone away: dictation only writes in the box, and the
/// message it leaves there is sent like a typed one, queued or steered behind the running turn.
#[test]
fn the_microphone_stays_while_the_model_is_working() {
    let w = words();
    let (fakes, _) = fakes(FakeTranscriber::new(Ok("also update the readme".into())));
    let mut x = Xade::start_with_voice(SIZE, fakes);

    x.write(crate::fake_provider::HOLD_PROMPT);
    x.send(Modifiers::COMMAND, Key::Enter);
    x.wait_for("the turn to be under way", |ui| {
        ui.query_by_label(xade::i18n::EN.chat.composer_stop)
            .is_some()
    });
    assert!(
        has(&x, w.mic_tip),
        "the microphone is still there while the model works"
    );

    click(&mut x, w.mic_tip);
    x.wait_for("the recording row", |ui| {
        ui.query_by_label(w.stop_tip).is_some()
    });
    click(&mut x, w.stop_tip);
    x.wait_for("the transcribed text", |ui| {
        ui.query_by_label(xade::i18n::EN.chat.composer_send)
            .is_some()
    });
    x.ui.run_ok();
    assert_eq!(x.draft(), "also update the readme");
    assert_eq!(
        x.prompts().len(),
        1,
        "the dictation waits in the box like typed text"
    );
}

/// × and Esc both throw the recording away: the chat box stays empty and the microphone returns.
#[test]
fn discarding_a_recording_with_the_button_or_escape_sends_and_adds_nothing() {
    let w = words();
    let (fakes, flags) = fakes(FakeTranscriber::new(Ok("never typed".into())));
    let mut x = Xade::start_with_voice(SIZE, fakes);

    click(&mut x, w.mic_tip);
    x.wait_for("the recording row", |ui| {
        ui.query_by_label(w.discard_tip).is_some()
    });
    click(&mut x, w.discard_tip);
    x.wait_for("the microphone back", |ui| {
        ui.query_by_label(w.mic_tip).is_some()
    });
    x.settle();
    assert_eq!(x.draft(), "");

    click(&mut x, w.mic_tip);
    x.wait_for("the second recording row", |ui| {
        ui.query_by_label(w.discard_tip).is_some()
    });
    x.ui.key_press_modifiers(Modifiers::NONE, Key::Escape);
    x.ui.run_ok();
    x.wait_for("the microphone back after Esc", |ui| {
        ui.query_by_label(w.mic_tip).is_some()
    });
    x.settle();
    assert_eq!(x.draft(), "");
    assert!(x.prompts().is_empty(), "nothing was sent");
    x.wait_until("both microphones released", |_| {
        let flags = flags.lock().unwrap();
        flags.len() == 2 && flags.iter().all(|f| f.load(Ordering::Relaxed))
    });
}

/// Fails the first time, then works.
struct Flaky(AtomicUsize);

impl Transcriber for Flaky {
    fn transcribe(
        &self,
        _wav: &[u8],
        _lang: Option<&str>,
        _cancel: &AtomicBool,
    ) -> Result<String, VoiceError> {
        if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
            Err(VoiceError::Transcribe("the engine hiccuped".into()))
        } else {
            Ok("second time lucky".into())
        }
    }
}

/// A failed transcription keeps the recording: Retry transcribes it again.
#[test]
fn a_failed_transcription_offers_retry_and_the_retry_fills_the_chat_box() {
    let w = words();
    let (fakes, _) = fakes(Flaky(AtomicUsize::new(0)));
    let mut x = Xade::start_with_voice(SIZE, fakes);

    click(&mut x, w.mic_tip);
    x.wait_for("the recording row", |ui| {
        ui.query_by_label(w.stop_tip).is_some()
    });
    click(&mut x, w.stop_tip);
    x.wait_for("Retry", |ui| ui.query_by_label(w.retry_tip).is_some());
    x.settle();
    assert_eq!(x.draft(), "", "nothing was typed by the failure");

    click(&mut x, w.retry_tip);
    x.wait_for("the retried text", |ui| {
        ui.query_by_label(xade::i18n::EN.chat.composer_send)
            .is_some()
    });
    x.settle();
    assert_eq!(x.draft(), "second time lucky");
    assert!(!has(&x, w.retry_tip), "Retry is gone once it worked");
}

/// A microphone that reports `diag` and has been recording for two seconds; the flags tell which
/// were let go.
fn mic_with(diag: CaptureDiag) -> (VoiceFakes, Arc<Mutex<Vec<Arc<AtomicBool>>>>) {
    let flags: Arc<Mutex<Vec<Arc<AtomicBool>>>> = Arc::default();
    let seen = flags.clone();
    let fakes = VoiceFakes {
        source: Arc::new(move || {
            let source = FakeSource::speech()
                .with_diag(diag.clone())
                .with_elapsed(std::time::Duration::from_secs(2));
            seen.lock().unwrap().push(source.cancelled_flag());
            Ok(Box::new(source) as Box<dyn AudioSource>)
        }),
        transcriber: Arc::new(FakeTranscriber::new(Ok("unused".into()))),
    };
    (fakes, flags)
}

fn open_voice_from_the_menu(x: &mut Xade) {
    let w = words();
    x.ui.get_by_label(icons::MENU).click();
    x.settle();
    x.ui.get_by_label(&icons::with(icons::MIC, xade::i18n::EN.windows.menu_voice))
        .click();
    x.wait_for("the Voice dialog", |ui| {
        ui.query_by_label(&icons::with(icons::MIC, w.setup_title))
            .is_some()
    });
}

/// The top-left menu opens the Voice dialog at any time; Test microphone shows the device and the
/// live state, and closing the dialog lets the microphone go.
#[test]
fn the_voice_menu_item_opens_a_microphone_test_that_ends_with_the_dialog() {
    let w = words();
    let (fakes, flags) = mic_with(CaptureDiag::fake());
    let mut x = Xade::start_with_voice(SIZE, fakes);
    open_voice_from_the_menu(&mut x);
    assert!(has(&x, w.mic_title));
    assert!(has(&x, &(w.mic_default)("Fake Microphone")));
    assert!(!has(&x, w.mic_receiving), "nothing before the test");

    click(&mut x, w.mic_test);
    x.wait_for("the live state", |ui| {
        ui.query_by_label(w.mic_receiving).is_some()
    });
    assert!(has(
        &x,
        &(w.mic_device)("Fake Microphone", 48_000, 2, "f32")
    ));
    assert!(has(&x, w.mic_test_stop));

    click(&mut x, w.mic_test_stop);
    x.wait_for("the test over", |ui| {
        ui.query_by_label(w.mic_test).is_some() && ui.query_by_label(w.mic_receiving).is_none()
    });
    click(&mut x, w.mic_test);
    x.wait_for("the second test", |ui| {
        ui.query_by_label(w.mic_receiving).is_some()
    });
    click(&mut x, w.done);
    x.wait_until("both microphones released", |_| {
        let flags = flags.lock().unwrap();
        flags.len() == 2 && flags.iter().all(|f| f.load(Ordering::Relaxed))
    });
}

/// A microphone that hands over only zeros, or never calls back, is named as such.
#[test]
fn the_microphone_test_names_zeros_and_a_device_that_never_calls_back() {
    let w = words();
    let zeros = CaptureDiag {
        nonzero: false,
        ..CaptureDiag::fake()
    };
    let (fakes, _) = mic_with(zeros);
    let mut x = Xade::start_with_voice(SIZE, fakes);
    open_voice_from_the_menu(&mut x);
    click(&mut x, w.mic_test);
    x.wait_for("only zeros", |ui| {
        ui.query_by_label(w.mic_only_zeros).is_some()
    });
    assert!(!has(&x, w.mic_receiving));
    drop(x);

    let silent = CaptureDiag {
        callbacks: 0,
        nonzero: false,
        ..CaptureDiag::fake()
    };
    let (fakes, _) = mic_with(silent);
    let mut x = Xade::start_with_voice(SIZE, fakes);
    open_voice_from_the_menu(&mut x);
    click(&mut x, w.mic_test);
    x.wait_for("no callbacks", |ui| {
        ui.query_by_label(w.mic_no_callbacks).is_some()
    });
}
