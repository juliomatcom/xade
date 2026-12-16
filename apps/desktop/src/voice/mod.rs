//! Voice input, all on this machine: the microphone (`capture`), the audio format (`wav`), the
//! model files (`models`) and the transcription itself, here. A recording becomes a 16 kHz mono
//! WAV; `whisper-cli` turns it into text; `VoiceWorker` runs one transcription at a time for the
//! desktop composer and for phones on the Remote Relay alike.

pub mod capture;
pub mod models;
pub mod runtime;
pub mod wav;

use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use xade_core::proc::{kill_group, kill_on_exit, LeadGroup};

/// Why a recording or a transcription did not produce text.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum VoiceError {
    #[error("whisper-cli is not installed")]
    NoBinary,
    #[error("no speech model is downloaded")]
    NoModel,
    #[error("no microphone was found")]
    NoMicrophone,
    #[error("microphone access was denied")]
    MicDenied,
    #[error("nothing was heard")]
    SilentAudio,
    /// The microphone opened but delivered no audio at all (the device it was).
    #[error("no audio arrived from {0}")]
    NoSignal(String),
    #[error("invalid audio: {0}")]
    InvalidWav(String),
    #[error("cancelled")]
    Cancelled,
    #[error("too many transcriptions are waiting")]
    Busy,
    #[error("recording failed: {0}")]
    Capture(String),
    #[error("transcription failed: {0}")]
    Transcribe(String),
    #[error("model download failed: {0}")]
    Download(String),
}

/// Turns speech into text.
pub trait Transcriber: Send + Sync {
    /// The text of `wav` (16 kHz mono 16-bit), in `lang` (an ISO code) or detected when `None`.
    /// Blocks; ends early with `Cancelled` once `cancel` is set.
    fn transcribe(
        &self,
        wav: &[u8],
        lang: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<String, VoiceError>;
}

/// Longest a single `whisper-cli` run may take before it is given up on.
const RUN_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How often a running `whisper-cli` is checked on.
const WAIT_STEP: Duration = Duration::from_millis(20);
/// Most of its output read back; a transcript of five minutes is far smaller.
const MAX_OUTPUT: u64 = 1024 * 1024;
/// Temp recordings left by a crash are removed once they are this old.
const STALE_TEMP: Duration = Duration::from_secs(60 * 60);

/// Transcribes by running the user's `whisper-cli` on a temp copy of the audio. One run per
/// recording keeps the app free of C++ and of a resident model; the child dies with a cancel.
pub struct WhisperCliTranscriber {
    cli: PathBuf,
    model: PathBuf,
    /// `<data dir>/voice-tmp/`, where each recording lives for the length of its run.
    temp_dir: PathBuf,
    timeout: Duration,
}

impl WhisperCliTranscriber {
    pub fn new(cli: PathBuf, model: PathBuf, data_dir: &Path) -> Self {
        let temp_dir = data_dir.join("voice-tmp");
        sweep_stale(&temp_dir);
        WhisperCliTranscriber {
            cli,
            model,
            temp_dir,
            timeout: RUN_TIMEOUT,
        }
    }
}

/// Whether `code` is a language voice input accepts: `auto`, or an ISO 639 code of two or three
/// lowercase letters. Anything else could be read by `whisper-cli` as another option.
pub fn valid_language(code: &str) -> bool {
    code == "auto"
        || ((2..=3).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase()))
}

/// The `-l` argument for `lang`.
fn language_arg(lang: Option<&str>) -> Result<&str, VoiceError> {
    match lang.map(str::trim) {
        None | Some("") => Ok("auto"),
        Some(code) if valid_language(code) => Ok(code),
        Some(other) => Err(VoiceError::Transcribe(format!(
            "unsupported language '{other}'"
        ))),
    }
}

/// Removes old `.wav` files a crashed run left in `dir`.
fn sweep_stale(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > STALE_TEMP);
        if old && path.extension().is_some_and(|e| e == "wav") {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// The recording on disk; gone when this drops, however the run ends.
struct TempWav(PathBuf);

impl Drop for TempWav {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The text `whisper-cli -nt` printed: its lines joined by spaces. Nothing, or only the model's
/// `[BLANK_AUDIO]` marker, means nothing was said.
fn parse_transcript(stdout: &str) -> Result<String, VoiceError> {
    let text = stdout
        .lines()
        .map(|line| line.replace("[BLANK_AUDIO]", ""))
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() {
        Err(VoiceError::SilentAudio)
    } else {
        Ok(text)
    }
}

/// A pipe read to its end on a thread, so the child never blocks on a full pipe.
fn drain(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(MAX_OUTPUT).read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    })
}

impl Transcriber for WhisperCliTranscriber {
    fn transcribe(
        &self,
        wav: &[u8],
        lang: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<String, VoiceError> {
        wav::validate_wav(wav).map_err(VoiceError::InvalidWav)?;
        if wav::is_silent_wav(wav) {
            return Err(VoiceError::SilentAudio);
        }
        let lang = language_arg(lang)?;
        if cancel.load(Ordering::Relaxed) {
            return Err(VoiceError::Cancelled);
        }
        std::fs::create_dir_all(&self.temp_dir)
            .map_err(|e| VoiceError::Transcribe(format!("cannot create the temp folder: {e}")))?;
        let input = TempWav(self.temp_dir.join(format!("{}.wav", uuid::Uuid::new_v4())));
        std::fs::write(&input.0, wav)
            .map_err(|e| VoiceError::Transcribe(format!("cannot write the recording: {e}")))?;
        let mut child = Command::new(&self.cli)
            .arg("-m")
            .arg(&self.model)
            .arg("-f")
            .arg(&input.0)
            .args(["-l", lang, "-nt", "-np"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .lead_group()
            .die_with_parent()
            .spawn()
            .map_err(|e| VoiceError::Transcribe(format!("cannot start whisper-cli: {e}")))?;
        kill_on_exit(&child);
        let stdout = drain(child.stdout.take());
        let stderr = drain(child.stderr.take());
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(e) => {
                    reap(&mut child);
                    return Err(VoiceError::Transcribe(e.to_string()));
                }
            }
            if cancel.load(Ordering::Relaxed) {
                reap(&mut child);
                return Err(VoiceError::Cancelled);
            }
            if started.elapsed() > self.timeout {
                reap(&mut child);
                return Err(VoiceError::Transcribe("whisper-cli took too long".into()));
            }
            std::thread::sleep(WAIT_STEP);
        };
        let stdout = stdout.join().unwrap_or_default();
        let stderr = stderr.join().unwrap_or_default();
        if !stderr.trim().is_empty() {
            tracing::debug!(stderr = %stderr.trim(), "whisper-cli stderr");
        }
        if !status.success() {
            let reason = stderr
                .lines()
                .map(str::trim)
                .rfind(|l| !l.is_empty())
                .unwrap_or("no error output");
            let short: String = reason.chars().take(160).collect();
            return Err(VoiceError::Transcribe(format!(
                "whisper-cli failed: {short}"
            )));
        }
        parse_transcript(&stdout)
    }
}

/// Kills the child's whole group and waits for it, so nothing is left running.
fn reap(child: &mut std::process::Child) {
    kill_group(child.id(), true);
    let _ = child.kill();
    let _ = child.wait();
}

/// A transcriber that answers with what the test says, after an optional wait.
pub struct FakeTranscriber {
    reply: Option<Result<String, VoiceError>>,
    delay: Duration,
    calls: AtomicUsize,
}

impl FakeTranscriber {
    /// Always answers `reply`.
    pub fn new(reply: Result<String, VoiceError>) -> Self {
        FakeTranscriber {
            reply: Some(reply),
            delay: Duration::ZERO,
            calls: AtomicUsize::new(0),
        }
    }

    /// Answers with the audio bytes read as text, so a test can tell its jobs apart.
    pub fn echo() -> Self {
        FakeTranscriber {
            reply: None,
            delay: Duration::ZERO,
            calls: AtomicUsize::new(0),
        }
    }

    pub fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    /// How many transcriptions were started.
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

impl Transcriber for FakeTranscriber {
    fn transcribe(
        &self,
        wav: &[u8],
        _lang: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<String, VoiceError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let until = Instant::now() + self.delay;
        while Instant::now() < until {
            if cancel.load(Ordering::Relaxed) {
                return Err(VoiceError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(VoiceError::Cancelled);
        }
        match &self.reply {
            Some(reply) => reply.clone(),
            None => Ok(String::from_utf8_lossy(wav).into_owned()),
        }
    }
}

/// Jobs that may wait behind the running one.
pub const MAX_QUEUED: usize = 3;

/// Gets the outcome of a job, exactly once, on the worker thread.
pub type Reply = Box<dyn FnOnce(Result<String, VoiceError>) + Send>;

/// One recording to transcribe.
pub struct VoiceJob {
    /// Names the job to `VoiceWorker::cancel`, within its owner.
    pub id: String,
    /// Who asked: `cancel_owner` stops everything of an owner (a phone that paused or left).
    pub owner: String,
    pub wav: Vec<u8>,
    pub lang: Option<String>,
}

struct Queued {
    job: VoiceJob,
    reply: Reply,
    cancel: Arc<AtomicBool>,
}

struct Running {
    id: String,
    owner: String,
    cancel: Arc<AtomicBool>,
}

struct State {
    /// What runs the jobs, or why nothing can: every job fails with that error.
    transcriber: Result<Arc<dyn Transcriber>, VoiceError>,
    queue: VecDeque<Queued>,
    running: Option<Running>,
    shutdown: bool,
}

struct Inner {
    state: Mutex<State>,
    wake: Condvar,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic never happens while the state is held half-updated, so a poisoned lock is
        // still sound.
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// The one place transcriptions run: a single thread, first come first served, shared by the
/// desktop and the phones. Every accepted job's reply is called exactly once.
pub struct VoiceWorker {
    inner: Arc<Inner>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl VoiceWorker {
    pub fn new(transcriber: Arc<dyn Transcriber>) -> Self {
        Self::with(Ok(transcriber))
    }

    /// A worker with nothing to run jobs on yet: they fail with `NoBinary` until
    /// `set_transcriber`.
    pub fn unconfigured() -> Self {
        Self::with(Err(VoiceError::NoBinary))
    }

    fn with(transcriber: Result<Arc<dyn Transcriber>, VoiceError>) -> Self {
        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                transcriber,
                queue: VecDeque::new(),
                running: None,
                shutdown: false,
            }),
            wake: Condvar::new(),
        });
        let worker = inner.clone();
        let thread = std::thread::Builder::new()
            .name("voice-worker".into())
            .spawn(move || run_worker(&worker))
            .map_err(|e| tracing::error!(error = %e, "cannot start the voice worker"))
            .ok();
        VoiceWorker {
            inner,
            thread: Mutex::new(thread),
        }
    }

    /// Uses `transcriber` from the next job on (the settings changed). A running job finishes
    /// with the old one.
    pub fn set_transcriber(&self, transcriber: Arc<dyn Transcriber>) {
        self.inner.lock().transcriber = Ok(transcriber);
    }

    /// Fails jobs from the next one on with `reason` (`NoBinary`, `NoModel`): the engine is gone.
    pub fn set_unavailable(&self, reason: VoiceError) {
        self.inner.lock().transcriber = Err(reason);
    }

    /// Queues `job`; `reply` gets its text or error later. `Busy` when `MAX_QUEUED` jobs already
    /// wait, in which case `reply` is dropped uncalled.
    pub fn submit(&self, job: VoiceJob, reply: Reply) -> Result<(), VoiceError> {
        let mut state = self.inner.lock();
        if state.shutdown || state.queue.len() >= MAX_QUEUED {
            return Err(VoiceError::Busy);
        }
        state.queue.push_back(Queued {
            job,
            reply,
            cancel: Arc::default(),
        });
        drop(state);
        self.inner.wake.notify_one();
        Ok(())
    }

    /// Cancels `owner`'s job `id`: dropped from the queue, or told to stop if it runs. Its reply
    /// gets `Cancelled`. Returns whether there was such a job.
    pub fn cancel(&self, owner: &str, id: &str) -> bool {
        self.cancel_where(|o, i| o == owner && i == id)
    }

    /// Cancels everything `owner` has queued or running.
    pub fn cancel_owner(&self, owner: &str) -> bool {
        self.cancel_where(|o, _| o == owner)
    }

    /// Jobs not yet finished, the running one included.
    pub fn pending(&self) -> usize {
        let state = self.inner.lock();
        state.queue.len() + usize::from(state.running.is_some())
    }

    fn cancel_where(&self, matches: impl Fn(&str, &str) -> bool) -> bool {
        let (dropped, running) = {
            let mut state = self.inner.lock();
            let mut dropped = Vec::new();
            let mut kept = VecDeque::new();
            for queued in state.queue.drain(..) {
                if matches(&queued.job.owner, &queued.job.id) {
                    dropped.push(queued);
                } else {
                    kept.push_back(queued);
                }
            }
            state.queue = kept;
            let running = state
                .running
                .as_ref()
                .filter(|r| matches(&r.owner, &r.id))
                .map(|r| r.cancel.store(true, Ordering::Release))
                .is_some();
            (dropped, running)
        };
        let any = running || !dropped.is_empty();
        // Replies run outside the lock: they may call back into the worker.
        for queued in dropped {
            call_reply(queued.reply, Err(VoiceError::Cancelled));
        }
        any
    }
}

impl VoiceWorker {
    /// Cancels every job, kills a running `whisper-cli` and ends the thread; later jobs are
    /// refused with `Busy`. The app calls it on exit; dropping the worker does the same.
    pub fn shutdown(&self) {
        let dropped: Vec<Queued> = {
            let mut state = self.inner.lock();
            state.shutdown = true;
            if let Some(running) = &state.running {
                running.cancel.store(true, Ordering::Release);
            }
            state.queue.drain(..).collect()
        };
        for queued in dropped {
            call_reply(queued.reply, Err(VoiceError::Cancelled));
        }
        self.inner.wake.notify_all();
        let thread = self.thread.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

impl Drop for VoiceWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// A reply that panics must not take the worker down with it.
fn call_reply(reply: Reply, result: Result<String, VoiceError>) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reply(result))).is_err() {
        tracing::error!("a voice reply panicked");
    }
}

fn run_worker(inner: &Inner) {
    loop {
        let (queued, transcriber) = {
            let mut state = inner.lock();
            loop {
                if state.shutdown {
                    return;
                }
                if let Some(queued) = state.queue.pop_front() {
                    state.running = Some(Running {
                        id: queued.job.id.clone(),
                        owner: queued.job.owner.clone(),
                        cancel: queued.cancel.clone(),
                    });
                    break (queued, state.transcriber.clone());
                }
                state = inner.wake.wait(state).unwrap_or_else(|p| p.into_inner());
            }
        };
        let Queued { job, reply, cancel } = queued;
        let result = match transcriber {
            Ok(transcriber) => {
                let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    transcriber.transcribe(&job.wav, job.lang.as_deref(), &cancel)
                }));
                let result = run.unwrap_or_else(|_| {
                    tracing::error!("a transcriber panicked");
                    Err(VoiceError::Transcribe("the transcriber crashed".into()))
                });
                // A transcriber that finished anyway must not deliver text nobody wants.
                if cancel.load(Ordering::Acquire) {
                    Err(VoiceError::Cancelled)
                } else {
                    result
                }
            }
            Err(reason) => Err(reason),
        };
        inner.lock().running = None;
        call_reply(reply, result);
    }
}

/// A microphone and a transcriber a test puts in the app (`Launch::voice`), so a run records and
/// transcribes with no hardware and no `whisper-cli`.
pub struct VoiceFakes {
    pub source: capture::SourceFactory,
    pub transcriber: Arc<dyn Transcriber>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn silent_cancel() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn transcript_lines_are_joined_and_trimmed() {
        assert_eq!(
            parse_transcript("  Hello there.  \n\n  How are you? \n"),
            Ok("Hello there. How are you?".into())
        );
        assert_eq!(parse_transcript("one"), Ok("one".into()));
    }

    #[test]
    fn empty_or_blank_audio_output_is_silence() {
        for out in [
            "",
            "\n \n",
            "[BLANK_AUDIO]",
            " [BLANK_AUDIO] \n[BLANK_AUDIO]\n",
        ] {
            assert_eq!(
                parse_transcript(out),
                Err(VoiceError::SilentAudio),
                "{out:?}"
            );
        }
        assert_eq!(
            parse_transcript("[BLANK_AUDIO] hi"),
            Ok("hi".into()),
            "speech next to the marker is kept"
        );
    }

    #[test]
    fn only_iso_codes_and_auto_reach_the_command_line() {
        assert_eq!(language_arg(None), Ok("auto"));
        assert_eq!(language_arg(Some(" auto ")), Ok("auto"));
        assert_eq!(language_arg(Some("")), Ok("auto"));
        assert_eq!(language_arg(Some("es")), Ok("es"));
        assert_eq!(language_arg(Some("yue")), Ok("yue"));
        for bad in ["-m", "--help", "english", "e", "EN", "e s", "../x"] {
            assert!(language_arg(Some(bad)).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn a_transcriber_rejects_invalid_audio_before_touching_disk() {
        let data = std::env::temp_dir().join(format!("xade-voice-{}", uuid::Uuid::new_v4()));
        let t = WhisperCliTranscriber::new("/bin/false".into(), "m".into(), &data);
        let r = t.transcribe(b"not a wav", None, &silent_cancel());
        assert!(matches!(r, Err(VoiceError::InvalidWav(_))));
        assert!(!data.join("voice-tmp").exists());
    }

    /// A shell script standing in for `whisper-cli`: it records its arguments and prints `out`.
    #[cfg(unix)]
    fn fake_cli(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("whisper-cli");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    fn setup(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xade-voice-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn good_wav() -> Vec<u8> {
        wav::encode_wav(&[1000i16; 800])
    }

    #[test]
    fn a_silent_recording_never_reaches_whisper_cli() {
        let t = WhisperCliTranscriber::new(
            PathBuf::from("/nonexistent/whisper-cli"),
            PathBuf::from("/nonexistent/model.bin"),
            &setup("silent"),
        );
        let silent = wav::encode_wav(&[0i16; 800]);
        assert_eq!(
            t.transcribe(&silent, None, &silent_cancel()),
            Err(VoiceError::SilentAudio)
        );
    }

    #[cfg(unix)]
    #[test]
    fn whisper_cli_is_run_with_the_expected_arguments_and_its_stdout_is_the_text() {
        let dir = setup("cli-ok");
        let args = dir.join("args.txt");
        let cli = fake_cli(
            &dir,
            &format!(
                "echo \"$@\" > {}\necho 'diagnostics' >&2\nprintf '  Hello\\n world \\n'",
                args.display()
            ),
        );
        let t = WhisperCliTranscriber::new(cli, "/m/model.bin".into(), &dir);
        let text = t
            .transcribe(&good_wav(), Some("es"), &silent_cancel())
            .unwrap();
        assert_eq!(text, "Hello world");
        let seen = std::fs::read_to_string(&args).unwrap();
        assert!(seen.starts_with("-m /m/model.bin -f "), "{seen}");
        assert!(seen.trim_end().ends_with("-l es -nt -np"), "{seen}");
        // The temp recording is gone.
        assert_eq!(std::fs::read_dir(dir.join("voice-tmp")).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn whisper_cli_reports_blank_audio_failure_and_missing_binary() {
        let dir = setup("cli-err");
        let blank = fake_cli(&dir, "echo '[BLANK_AUDIO]'");
        let t = WhisperCliTranscriber::new(blank, "m".into(), &dir);
        assert_eq!(
            t.transcribe(&good_wav(), None, &silent_cancel()),
            Err(VoiceError::SilentAudio)
        );
        let failing = fake_cli(&dir, "echo 'error: bad model' >&2\nexit 3");
        let t = WhisperCliTranscriber::new(failing, "m".into(), &dir);
        let err = t
            .transcribe(&good_wav(), None, &silent_cancel())
            .unwrap_err();
        assert!(
            matches!(&err, VoiceError::Transcribe(m) if m.contains("bad model")),
            "{err}"
        );
        assert_eq!(std::fs::read_dir(dir.join("voice-tmp")).unwrap().count(), 0);
        let t = WhisperCliTranscriber::new(dir.join("missing"), "m".into(), &dir);
        assert!(matches!(
            t.transcribe(&good_wav(), None, &silent_cancel()),
            Err(VoiceError::Transcribe(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_kills_whisper_cli_and_removes_the_recording() {
        let dir = setup("cli-cancel");
        let cli = fake_cli(&dir, "sleep 30");
        let t = Arc::new(WhisperCliTranscriber::new(cli, "m".into(), &dir));
        let cancel = Arc::new(AtomicBool::new(false));
        let (t2, c2) = (t.clone(), cancel.clone());
        let started = Instant::now();
        let run = std::thread::spawn(move || t2.transcribe(&good_wav(), None, &c2));
        std::thread::sleep(Duration::from_millis(200));
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(run.join().unwrap(), Err(VoiceError::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(std::fs::read_dir(dir.join("voice-tmp")).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_run_past_the_timeout_is_killed() {
        let dir = setup("cli-timeout");
        let cli = fake_cli(&dir, "sleep 30");
        let mut t = WhisperCliTranscriber::new(cli, "m".into(), &dir);
        t.timeout = Duration::from_millis(150);
        let err = t
            .transcribe(&good_wav(), None, &silent_cancel())
            .unwrap_err();
        assert!(
            matches!(&err, VoiceError::Transcribe(m) if m.contains("too long")),
            "{err}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn stale_recordings_are_swept_but_fresh_ones_and_other_files_stay() {
        let dir = setup("sweep").join("voice-tmp");
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("old.wav");
        let fresh = dir.join("fresh.wav");
        let other = dir.join("notes.txt");
        for f in [&old, &fresh, &other] {
            std::fs::write(f, "x").unwrap();
        }
        let long_ago = SystemTime::now() - Duration::from_secs(2 * 60 * 60);
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&other)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        sweep_stale(&dir);
        assert!(!old.exists());
        assert!(fresh.exists());
        assert!(other.exists());
    }

    fn job(owner: &str, id: &str) -> VoiceJob {
        VoiceJob {
            id: id.into(),
            owner: owner.into(),
            wav: id.as_bytes().to_vec(),
            lang: None,
        }
    }

    /// A reply that sends `(tag, result)` down `tx`.
    fn tagged(tx: &mpsc::Sender<(String, Result<String, VoiceError>)>, tag: &str) -> Reply {
        let (tx, tag) = (tx.clone(), tag.to_string());
        Box::new(move |result| {
            let _ = tx.send((tag, result));
        })
    }

    fn recv(
        rx: &mpsc::Receiver<(String, Result<String, VoiceError>)>,
    ) -> (String, Result<String, VoiceError>) {
        rx.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    #[test]
    fn jobs_run_one_at_a_time_in_order() {
        let worker = VoiceWorker::new(Arc::new(
            FakeTranscriber::echo().with_delay(Duration::from_millis(20)),
        ));
        let (tx, rx) = mpsc::channel();
        for id in ["a", "b", "c"] {
            worker.submit(job("desk", id), tagged(&tx, id)).unwrap();
        }
        for id in ["a", "b", "c"] {
            assert_eq!(recv(&rx), (id.to_string(), Ok(id.to_string())));
        }
        assert_eq!(worker.pending(), 0);
    }

    #[test]
    fn the_queue_holds_three_behind_the_running_job_and_then_says_busy() {
        let worker = VoiceWorker::new(Arc::new(
            FakeTranscriber::echo().with_delay(Duration::from_millis(300)),
        ));
        let (tx, rx) = mpsc::channel();
        worker.submit(job("o", "run"), tagged(&tx, "run")).unwrap();
        // Wait for it to leave the queue and start.
        while worker.pending() == 0 || worker.inner.lock().running.is_none() {
            std::thread::sleep(Duration::from_millis(2));
        }
        for id in ["q1", "q2", "q3"] {
            worker.submit(job("o", id), tagged(&tx, id)).unwrap();
        }
        assert_eq!(
            worker.submit(job("o", "q4"), tagged(&tx, "q4")),
            Err(VoiceError::Busy)
        );
        let mut done = Vec::new();
        for _ in 0..4 {
            done.push(recv(&rx).0);
        }
        assert_eq!(done, ["run", "q1", "q2", "q3"]);
        // The rejected job's reply never fires.
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn cancelling_a_queued_job_replies_cancelled_and_spares_the_others() {
        let worker = VoiceWorker::new(Arc::new(
            FakeTranscriber::echo().with_delay(Duration::from_millis(150)),
        ));
        let (tx, rx) = mpsc::channel();
        worker.submit(job("o", "a"), tagged(&tx, "a")).unwrap();
        worker.submit(job("o", "b"), tagged(&tx, "b")).unwrap();
        worker.submit(job("o", "c"), tagged(&tx, "c")).unwrap();
        assert!(worker.cancel("o", "b"));
        assert!(!worker.cancel("o", "b"), "already gone");
        assert!(
            !worker.cancel("other", "c"),
            "another owner's id does not match"
        );
        let mut seen = Vec::new();
        for _ in 0..3 {
            seen.push(recv(&rx));
        }
        assert!(seen.contains(&("b".into(), Err(VoiceError::Cancelled))));
        assert!(seen.contains(&("a".into(), Ok("a".into()))));
        assert!(seen.contains(&("c".into(), Ok("c".into()))));
    }

    #[test]
    fn cancelling_the_running_job_stops_it() {
        let transcriber = Arc::new(FakeTranscriber::echo().with_delay(Duration::from_secs(30)));
        let worker = VoiceWorker::new(transcriber.clone());
        let (tx, rx) = mpsc::channel();
        worker
            .submit(job("o", "slow"), tagged(&tx, "slow"))
            .unwrap();
        while transcriber.calls() == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(worker.cancel("o", "slow"));
        assert_eq!(recv(&rx), ("slow".into(), Err(VoiceError::Cancelled)));
        assert_eq!(worker.pending(), 0);
    }

    #[test]
    fn cancel_owner_drops_that_owners_running_and_queued_jobs_only() {
        let transcriber = Arc::new(FakeTranscriber::echo().with_delay(Duration::from_millis(200)));
        let worker = VoiceWorker::new(transcriber.clone());
        let (tx, rx) = mpsc::channel();
        worker
            .submit(job("phone", "p1"), tagged(&tx, "p1"))
            .unwrap();
        while transcriber.calls() == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        worker.submit(job("desk", "d1"), tagged(&tx, "d1")).unwrap();
        worker
            .submit(job("phone", "p2"), tagged(&tx, "p2"))
            .unwrap();
        assert!(worker.cancel_owner("phone"));
        let mut seen = Vec::new();
        for _ in 0..3 {
            seen.push(recv(&rx));
        }
        assert!(seen.contains(&("p1".into(), Err(VoiceError::Cancelled))));
        assert!(seen.contains(&("p2".into(), Err(VoiceError::Cancelled))));
        assert!(seen.contains(&("d1".into(), Ok("d1".into()))));
    }

    /// Ignores its cancel flag and answers with text after a moment.
    struct Stubborn(AtomicUsize);

    impl Transcriber for Stubborn {
        fn transcribe(
            &self,
            _wav: &[u8],
            _lang: Option<&str>,
            _cancel: &AtomicBool,
        ) -> Result<String, VoiceError> {
            self.0.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(150));
            Ok("too late".into())
        }
    }

    #[test]
    fn a_cancelled_job_never_delivers_text_even_when_the_transcriber_finishes() {
        let stubborn = Arc::new(Stubborn(AtomicUsize::new(0)));
        let worker = VoiceWorker::new(stubborn.clone());
        let (tx, rx) = mpsc::channel();
        worker.submit(job("o", "1"), tagged(&tx, "1")).unwrap();
        while stubborn.0.load(Ordering::Relaxed) == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(worker.cancel("o", "1"));
        assert_eq!(recv(&rx), ("1".into(), Err(VoiceError::Cancelled)));
    }

    #[test]
    fn a_worker_with_no_engine_fails_jobs_with_the_reason_until_one_is_set() {
        let worker = VoiceWorker::unconfigured();
        let (tx, rx) = mpsc::channel();
        worker.submit(job("o", "1"), tagged(&tx, "1")).unwrap();
        assert_eq!(recv(&rx), ("1".into(), Err(VoiceError::NoBinary)));
        worker.set_unavailable(VoiceError::NoModel);
        worker.submit(job("o", "2"), tagged(&tx, "2")).unwrap();
        assert_eq!(recv(&rx), ("2".into(), Err(VoiceError::NoModel)));
        worker.set_transcriber(Arc::new(FakeTranscriber::new(Ok("ok".into()))));
        worker.submit(job("o", "3"), tagged(&tx, "3")).unwrap();
        assert_eq!(recv(&rx), ("3".into(), Ok("ok".into())));
    }

    #[test]
    fn shutting_down_twice_is_harmless_and_refuses_new_jobs() {
        let worker = VoiceWorker::new(Arc::new(FakeTranscriber::echo()));
        worker.shutdown();
        worker.shutdown();
        let (tx, _rx) = mpsc::channel();
        assert_eq!(
            worker.submit(job("o", "1"), tagged(&tx, "1")),
            Err(VoiceError::Busy)
        );
    }

    #[test]
    fn languages_are_auto_or_an_iso_code() {
        for ok in ["auto", "en", "es", "yue"] {
            assert!(valid_language(ok), "{ok}");
        }
        for bad in ["", "e", "english", "EN", "-m", "e1"] {
            assert!(!valid_language(bad), "{bad}");
        }
    }

    #[test]
    fn errors_and_a_new_transcriber_reach_the_next_job() {
        let worker = VoiceWorker::new(Arc::new(FakeTranscriber::new(Err(VoiceError::NoModel))));
        let (tx, rx) = mpsc::channel();
        worker.submit(job("o", "1"), tagged(&tx, "1")).unwrap();
        assert_eq!(recv(&rx), ("1".into(), Err(VoiceError::NoModel)));
        worker.set_transcriber(Arc::new(FakeTranscriber::new(Ok("fixed".into()))));
        worker.submit(job("o", "2"), tagged(&tx, "2")).unwrap();
        assert_eq!(recv(&rx), ("2".into(), Ok("fixed".into())));
    }

    #[test]
    fn dropping_the_worker_cancels_what_is_left_and_joins() {
        let transcriber = Arc::new(FakeTranscriber::echo().with_delay(Duration::from_secs(30)));
        let worker = VoiceWorker::new(transcriber.clone());
        let (tx, rx) = mpsc::channel();
        worker.submit(job("o", "run"), tagged(&tx, "run")).unwrap();
        while transcriber.calls() == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        worker
            .submit(job("o", "wait"), tagged(&tx, "wait"))
            .unwrap();
        let started = Instant::now();
        drop(worker);
        assert!(started.elapsed() < Duration::from_secs(5));
        let mut seen = [recv(&rx), recv(&rx)];
        seen.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(seen[0], ("run".into(), Err(VoiceError::Cancelled)));
        assert_eq!(seen[1], ("wait".into(), Err(VoiceError::Cancelled)));
    }

    #[test]
    fn a_panicking_reply_does_not_stop_the_worker() {
        let worker = VoiceWorker::new(Arc::new(FakeTranscriber::echo()));
        let (tx, rx) = mpsc::channel();
        worker
            .submit(job("o", "boom"), Box::new(|_| panic!("reply panicked")))
            .unwrap();
        worker.submit(job("o", "ok"), tagged(&tx, "ok")).unwrap();
        assert_eq!(recv(&rx), ("ok".into(), Ok("ok".into())));
    }

    #[test]
    fn errors_read_as_sentences() {
        assert_eq!(
            VoiceError::Busy.to_string(),
            "too many transcriptions are waiting"
        );
        assert_eq!(
            VoiceError::Transcribe("x".into()).to_string(),
            "transcription failed: x"
        );
    }
}
