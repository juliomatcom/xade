//! The demo's microphone: what a person says into the composer. The app records and transcribes
//! through `VoiceFakes`; here the "microphone" draws a speech-shaped wave by the video's clock and
//! the "transcriber" answers with the words the story scripted, once the camera lets it.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use xade::voice::capture::{AudioSource, CaptureDiag, FakeSource};
use xade::voice::{Transcriber, VoiceError, VoiceFakes};

use crate::stage::FPS;

/// How fast the narrator speaks.
pub const WORDS_PER_SEC: f32 = 3.2;

#[derive(Clone, Default)]
pub struct Mic {
    /// The video frame being shot, set by the camera.
    clock: Arc<AtomicU32>,
    /// Open once the transcription may finish.
    gate: Arc<AtomicBool>,
    said: Arc<Mutex<VecDeque<String>>>,
}

impl Mic {
    pub fn fakes(&self) -> VoiceFakes {
        let clock = self.clock.clone();
        VoiceFakes {
            source: Arc::new(move || {
                Ok(Box::new(Speech {
                    start: clock.load(Ordering::Relaxed),
                    clock: clock.clone(),
                }) as Box<dyn AudioSource>)
            }),
            transcriber: Arc::new(Narrator {
                gate: self.gate.clone(),
                said: self.said.clone(),
            }),
        }
    }

    pub fn tick(&self, shot: u32) {
        self.clock.store(shot, Ordering::Relaxed);
    }

    /// The words the next transcription answers with, held back until `release`.
    pub fn say(&self, words: &str) {
        self.gate.store(false, Ordering::Relaxed);
        self.said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(words.to_string());
    }

    pub fn release(&self) {
        self.gate.store(true, Ordering::Relaxed);
    }
}

/// A voice: bursts of syllables with a breath between phrases.
struct Speech {
    clock: Arc<AtomicU32>,
    start: u32,
}

impl Speech {
    fn seconds(&self) -> f32 {
        self.clock
            .load(Ordering::Relaxed)
            .saturating_sub(self.start) as f32
            / FPS as f32
    }
}

impl AudioSource for Speech {
    fn level(&self) -> f32 {
        let t = self.seconds();
        let syllables = (t * 17.0).sin().abs() * (t * 6.3 + 1.0).sin().abs();
        let phrase = ((t * 0.9).sin() * 0.5 + 0.62).clamp(0.0, 1.0);
        (0.1 + 0.8 * syllables * phrase).clamp(0.0, 1.0)
    }

    fn elapsed(&self) -> Duration {
        Duration::from_secs_f32(self.seconds())
    }

    fn diagnostics(&self) -> CaptureDiag {
        CaptureDiag::fake()
    }

    fn capped(&self) -> bool {
        false
    }

    fn stop(self: Box<Self>) -> Result<Vec<u8>, VoiceError> {
        Box::new(FakeSource::speech()).stop()
    }

    fn cancel(self: Box<Self>) {}
}

struct Narrator {
    gate: Arc<AtomicBool>,
    said: Arc<Mutex<VecDeque<String>>>,
}

impl Transcriber for Narrator {
    fn transcribe(
        &self,
        _wav: &[u8],
        _lang: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<String, VoiceError> {
        while !self.gate.load(Ordering::Relaxed) {
            if cancel.load(Ordering::Relaxed) {
                return Err(VoiceError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let words = self
            .said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        words.ok_or(VoiceError::SilentAudio)
    }
}
