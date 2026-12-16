//! Recording the microphone. `CpalSource` is the real one: the default input device only, on a
//! thread of its own (a `cpal::Stream` must not cross threads), resampled to 16 kHz mono as the
//! audio arrives so five minutes never hold more than 9.6 MB. `FakeSource` stands in for it in
//! tests and the e2e flows.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};

use super::wav::{self, Resampler, MAX_DURATION_SECS, SAMPLE_RATE};
use super::VoiceError;

/// A recording in progress. Dropping it discards the audio.
pub trait AudioSource: Send {
    /// How loud it is right now, `0.0..=1.0`, smoothed for drawing a wave.
    fn level(&self) -> f32;
    /// How much has been recorded.
    fn elapsed(&self) -> Duration;
    /// Whether the recording reached `MAX_DURATION_SECS` and stopped taking audio; the caller
    /// should `stop` it.
    fn capped(&self) -> bool;
    /// Ends the recording and returns it as a 16 kHz mono WAV. `SilentAudio` when there is
    /// nothing worth transcribing.
    fn stop(self: Box<Self>) -> Result<Vec<u8>, VoiceError>;
    /// Ends the recording and throws the audio away.
    fn cancel(self: Box<Self>);
}

/// Loudness (RMS of full scale) that fills the meter; speech at a desk sits well below it.
const LEVEL_GAIN: f32 = 6.0;
/// How much of the previous level stays each chunk once the sound drops.
const LEVEL_DECAY: f32 = 0.85;
/// How long the capture thread waits for audio before it checks whether it was told to stop.
const POLL: Duration = Duration::from_millis(40);
/// How long opening the microphone may take (the first use can wait on a permission prompt).
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// The meter's next value: it jumps up to a louder sound and falls back gradually.
fn smooth_level(prev: f32, rms: f32) -> f32 {
    let target = (rms * LEVEL_GAIN).min(1.0);
    if target > prev {
        target
    } else {
        prev * LEVEL_DECAY + target * (1.0 - LEVEL_DECAY)
    }
}

/// The audio taken so far, shared by the capture thread and the source's owner.
#[derive(Default)]
struct Shared {
    /// `f32` bits of the smoothed level.
    level: AtomicU32,
    /// 16 kHz samples recorded.
    captured: AtomicU64,
    capped: AtomicBool,
    stop: AtomicBool,
    /// The last error the audio stream reported.
    failure: Mutex<Option<String>>,
}

/// What the capture thread does with each chunk: resample, meter and stop at the cap.
struct Recorder {
    resampler: Resampler,
    pcm: Vec<i16>,
    level: f32,
    cap: usize,
}

impl Recorder {
    fn new(channels: u16, rate: u32, cap: usize) -> Self {
        Recorder {
            resampler: Resampler::new(channels, rate),
            pcm: Vec::new(),
            level: 0.0,
            cap,
        }
    }

    /// Takes a chunk; `false` once the cap is reached and nothing more is kept.
    fn push(&mut self, chunk: &[f32]) -> bool {
        if !chunk.is_empty() {
            let mean_square = chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32;
            self.level = smooth_level(self.level, mean_square.sqrt());
        }
        self.resampler.push(chunk, &mut self.pcm);
        self.pcm.truncate(self.cap);
        self.pcm.len() < self.cap
    }
}

pub struct CpalSource {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<Vec<i16>>>,
}

impl CpalSource {
    /// Opens the default input device and starts recording. Blocks until the device is open (or
    /// fails), so call it off the UI thread.
    pub fn start() -> Result<Self, VoiceError> {
        let shared = Arc::new(Shared::default());
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let for_thread = shared.clone();
        let thread = std::thread::Builder::new()
            .name("voice-capture".into())
            .spawn(move || capture(for_thread, ready_tx))
            .map_err(|e| VoiceError::Capture(e.to_string()))?;
        match ready_rx.recv_timeout(OPEN_TIMEOUT) {
            Ok(Ok(())) => Ok(CpalSource {
                shared,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                // The device is stuck opening; the thread leaves as soon as it gets free.
                shared.stop.store(true, Ordering::Relaxed);
                Err(VoiceError::Capture(
                    "the microphone did not open in time".into(),
                ))
            }
        }
    }

    /// Stops the thread and takes what it recorded.
    fn finish(&mut self) -> Vec<i16> {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.thread
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or_default()
    }
}

impl AudioSource for CpalSource {
    fn level(&self) -> f32 {
        f32::from_bits(self.shared.level.load(Ordering::Relaxed))
    }

    fn elapsed(&self) -> Duration {
        let samples = self.shared.captured.load(Ordering::Relaxed);
        Duration::from_secs_f64(samples as f64 / f64::from(SAMPLE_RATE))
    }

    fn capped(&self) -> bool {
        self.shared.capped.load(Ordering::Relaxed)
    }

    fn stop(mut self: Box<Self>) -> Result<Vec<u8>, VoiceError> {
        let pcm = self.finish();
        let failure = self.shared.failure.lock().ok().and_then(|f| f.clone());
        if pcm.is_empty() {
            return Err(failure.map_or(VoiceError::SilentAudio, VoiceError::Capture));
        }
        if let Some(reason) = failure {
            tracing::warn!(%reason, "microphone stream reported an error; keeping the audio so far");
        }
        check_audio(&pcm)?;
        Ok(wav::encode_wav(&pcm))
    }

    fn cancel(mut self: Box<Self>) {
        self.finish();
    }
}

/// Whether a recording holds anything to transcribe: digital zeros mean the system denied the
/// microphone (macOS does that instead of reporting it), faint noise means nobody spoke.
fn check_audio(pcm: &[i16]) -> Result<(), VoiceError> {
    if wav::is_digital_silence(pcm) {
        Err(VoiceError::MicDenied)
    } else if wav::is_silent(pcm) {
        Err(VoiceError::SilentAudio)
    } else {
        Ok(())
    }
}

impl Drop for CpalSource {
    fn drop(&mut self) {
        self.finish();
    }
}

/// The capture thread: opens the stream, reports whether that worked, then collects audio until
/// told to stop or the cap is hit.
fn capture(shared: Arc<Shared>, ready: mpsc::SyncSender<Result<(), VoiceError>>) -> Vec<i16> {
    let (tx, rx) = mpsc::channel::<Vec<f32>>();
    let (stream, channels, rate) = match open_stream(&shared, tx) {
        Ok(opened) => opened,
        Err(e) => {
            let _ = ready.send(Err(e));
            return Vec::new();
        }
    };
    if ready.send(Ok(())).is_err() {
        // Nobody waits for this recording any more.
        return Vec::new();
    }
    let cap = (MAX_DURATION_SECS * u64::from(SAMPLE_RATE)) as usize;
    let mut rec = Recorder::new(channels, rate, cap);
    let mut take = |chunk: &[f32], shared: &Shared| {
        let more = rec.push(chunk);
        shared.level.store(rec.level.to_bits(), Ordering::Relaxed);
        shared
            .captured
            .store(rec.pcm.len() as u64, Ordering::Relaxed);
        if !more {
            shared.capped.store(true, Ordering::Relaxed);
        }
        more
    };
    'record: while !shared.stop.load(Ordering::Relaxed) {
        match rx.recv_timeout(POLL) {
            Ok(chunk) => {
                if !take(&chunk, &shared) {
                    break 'record;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // What the audio callback queued before the stream closed still belongs to the recording.
    drop(stream);
    while let Ok(chunk) = rx.try_recv() {
        if !take(&chunk, &shared) {
            break;
        }
    }
    rec.pcm
}

fn open_stream(
    shared: &Arc<Shared>,
    tx: Sender<Vec<f32>>,
) -> Result<(cpal::Stream, u16, u32), VoiceError> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or(VoiceError::NoMicrophone)?;
    let supported = device.default_input_config().map_err(map_error)?;
    let (channels, rate, format) = (
        supported.channels(),
        supported.sample_rate(),
        supported.sample_format(),
    );
    let config = supported.config();
    let failed = shared.clone();
    let on_error = move |e: cpal::Error| {
        // A route change keeps the stream running.
        if e.kind() == ErrorKind::DeviceChanged {
            tracing::debug!("microphone route changed");
            return;
        }
        tracing::warn!(error = %e, "microphone stream error");
        if let Ok(mut failure) = failed.failure.lock() {
            *failure = Some(e.to_string());
        }
    };
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, tx, on_error),
        SampleFormat::F64 => build::<f64>(&device, &config, tx, on_error),
        SampleFormat::I16 => build::<i16>(&device, &config, tx, on_error),
        SampleFormat::I32 => build::<i32>(&device, &config, tx, on_error),
        SampleFormat::I8 => build::<i8>(&device, &config, tx, on_error),
        SampleFormat::U16 => build::<u16>(&device, &config, tx, on_error),
        SampleFormat::U8 => build::<u8>(&device, &config, tx, on_error),
        other => {
            return Err(VoiceError::Capture(format!(
                "unsupported microphone sample format {other:?}"
            )))
        }
    }
    .map_err(map_error)?;
    stream.play().map_err(map_error)?;
    Ok((stream, channels, rate))
}

/// An input stream over samples of type `T`. The callback only converts and hands the chunk over;
/// the capture thread does the work, so the audio thread never waits.
fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    tx: Sender<Vec<f32>>,
    on_error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    device.build_input_stream(
        *config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            let chunk = data.iter().map(|s| s.to_sample::<f32>()).collect();
            let _ = tx.send(chunk);
        },
        on_error,
        None,
    )
}

fn map_error(e: cpal::Error) -> VoiceError {
    match e.kind() {
        ErrorKind::PermissionDenied => VoiceError::MicDenied,
        ErrorKind::DeviceNotAvailable => VoiceError::NoMicrophone,
        _ => VoiceError::Capture(e.to_string()),
    }
}

/// A source that records nothing and answers with what the test says.
pub struct FakeSource {
    result: Result<Vec<u8>, VoiceError>,
    level: f32,
    elapsed: Duration,
    capped: bool,
    cancelled: Arc<AtomicBool>,
}

impl FakeSource {
    /// A recording that stops with `result`.
    pub fn new(result: Result<Vec<u8>, VoiceError>) -> Self {
        FakeSource {
            result,
            level: 0.5,
            elapsed: Duration::from_secs(1),
            capped: false,
            cancelled: Arc::default(),
        }
    }

    /// A recording of half a second of tone, which is not silent.
    pub fn speech() -> Self {
        let pcm: Vec<i16> = (0..SAMPLE_RATE / 2)
            .map(|i| ((i as f32 * 0.3).sin() * 9000.0) as i16)
            .collect();
        Self::new(Ok(wav::encode_wav(&pcm)))
    }

    /// A recording with nothing in it.
    pub fn silence() -> Self {
        Self::new(Err(VoiceError::SilentAudio))
    }

    pub fn with_level(mut self, level: f32) -> Self {
        self.level = level;
        self
    }

    pub fn with_elapsed(mut self, elapsed: Duration) -> Self {
        self.elapsed = elapsed;
        self
    }

    /// Pretends the five-minute cap was hit.
    pub fn with_capped(mut self) -> Self {
        self.capped = true;
        self
    }

    /// Turns true once the source is cancelled; take it before boxing the source.
    pub fn cancelled_flag(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }
}

impl AudioSource for FakeSource {
    fn level(&self) -> f32 {
        self.level
    }

    fn elapsed(&self) -> Duration {
        self.elapsed
    }

    fn capped(&self) -> bool {
        self.capped
    }

    fn stop(self: Box<Self>) -> Result<Vec<u8>, VoiceError> {
        self.result
    }

    fn cancel(self: Box<Self>) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// Opens a microphone: the app's way to start a recording, so a test can swap in a fake one.
/// Blocks while the device opens.
pub type SourceFactory = Arc<dyn Fn() -> Result<Box<dyn AudioSource>, VoiceError> + Send + Sync>;

/// The factory of the real microphone.
pub fn cpal_factory() -> SourceFactory {
    Arc::new(|| CpalSource::start().map(|s| Box::new(s) as Box<dyn AudioSource>))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_level_jumps_up_and_falls_back_slowly() {
        let up = smooth_level(0.0, 0.1);
        assert!((up - 0.6).abs() < 1e-6);
        let down = smooth_level(up, 0.0);
        assert!(down < up && down > up * 0.8, "{down}");
        // Loud input saturates at 1.
        assert_eq!(smooth_level(0.0, 1.0), 1.0);
        assert_eq!(smooth_level(0.0, 0.0), 0.0);
    }

    #[test]
    fn the_recorder_resamples_and_meters() {
        let mut rec = Recorder::new(2, 48_000, 16_000 * 10);
        // One second of loud stereo at 48 kHz.
        let loud = vec![0.5f32; 96_000];
        assert!(rec.push(&loud));
        assert!(
            (15_990..=16_000).contains(&rec.pcm.len()),
            "{}",
            rec.pcm.len()
        );
        assert!(rec.level > 0.9);
        // Quiet audio lets the meter fall, not drop to zero at once.
        let before = rec.level;
        assert!(rec.push(&vec![0.0f32; 960]));
        assert!(rec.level < before && rec.level > 0.0);
    }

    #[test]
    fn the_recorder_stops_at_the_cap_and_keeps_no_more() {
        let mut rec = Recorder::new(1, 16_000, 1_000);
        assert!(rec.push(&vec![0.2f32; 600]));
        assert!(!rec.push(&vec![0.2f32; 600]));
        assert_eq!(rec.pcm.len(), 1_000);
        assert!(!rec.push(&vec![0.2f32; 600]));
        assert_eq!(rec.pcm.len(), 1_000);
    }

    #[test]
    fn the_cap_is_five_minutes_of_wav_under_the_size_limit() {
        let cap = (MAX_DURATION_SECS * u64::from(SAMPLE_RATE)) as usize;
        assert!(cap * 2 + 44 <= wav::MAX_WAV_BYTES);
    }

    #[test]
    fn a_fake_source_stops_with_its_audio() {
        let source = FakeSource::speech()
            .with_level(0.8)
            .with_elapsed(Duration::from_secs(3));
        assert_eq!(source.level(), 0.8);
        assert_eq!(source.elapsed(), Duration::from_secs(3));
        assert!(!source.capped());
        let bytes = Box::new(source).stop().unwrap();
        assert_eq!(wav::validate_wav(&bytes), Ok(()));
    }

    #[test]
    fn zeros_read_as_a_denied_microphone_and_faint_noise_as_silence() {
        assert_eq!(check_audio(&vec![0i16; 16_000]), Err(VoiceError::MicDenied));
        // Short zeros (a pause before a word) and quiet noise are only silence.
        assert_eq!(
            check_audio(&vec![0i16; 4_000]),
            Err(VoiceError::SilentAudio)
        );
        let noise: Vec<i16> = (0..16_000).map(|i| (i % 3) as i16 - 1).collect();
        assert_eq!(check_audio(&noise), Err(VoiceError::SilentAudio));
        assert_eq!(check_audio(&[8000, -8000, 8000, -8000]), Ok(()));
    }

    #[test]
    fn a_fake_source_can_be_silent_capped_or_failing() {
        assert_eq!(
            Box::new(FakeSource::silence()).stop(),
            Err(VoiceError::SilentAudio)
        );
        assert!(FakeSource::speech().with_capped().capped());
        let failing = FakeSource::new(Err(VoiceError::MicDenied));
        assert_eq!(Box::new(failing).stop(), Err(VoiceError::MicDenied));
    }

    #[test]
    fn cancelling_a_fake_source_raises_its_flag() {
        let source = FakeSource::speech();
        let flag = source.cancelled_flag();
        assert!(!flag.load(Ordering::Relaxed));
        Box::new(source).cancel();
        assert!(flag.load(Ordering::Relaxed));
    }

    /// Opens the real microphone for a second; run with `--ignored` on a machine that has one.
    #[test]
    #[ignore = "needs a microphone"]
    fn the_real_microphone_records_a_valid_wav_or_reports_why_not() {
        let source = match CpalSource::start() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("no recording: {e}");
                return;
            }
        };
        std::thread::sleep(Duration::from_secs(1));
        assert!(source.elapsed() > Duration::from_millis(500));
        match Box::new(source).stop() {
            Ok(bytes) => assert_eq!(wav::validate_wav(&bytes), Ok(())),
            Err(e) => assert_eq!(e, VoiceError::SilentAudio),
        }
    }
}
