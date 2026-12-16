//! Voice input in the composer: the microphone where Send would be, the recording row, the text
//! landing in the chat box (never sent by itself), cancel, Retry and the setup dialog. A fake
//! microphone and transcriber stand in for the hardware and `whisper-cli`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use xade::icons;
use xade::voice::capture::{AudioSource, FakeSource};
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
