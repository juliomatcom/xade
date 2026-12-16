//! The words of voice input: the composer's recording row, its toasts, the setup dialog and the
//! Status row, with their English.

/// One field per text: `&'static str` when fixed, `fn` when built from values.
pub struct Strings {
    /// Name and tooltip of the microphone button.
    pub mic_tip: &'static str,
    /// Name and tooltip of the button that ends a recording and transcribes it.
    pub stop_tip: &'static str,
    /// Name and tooltip of the button that throws a recording away.
    pub discard_tip: &'static str,
    /// Name and tooltip of the button that gives up on a transcription under way.
    pub cancel_tip: &'static str,
    /// Name and tooltip of the button that transcribes the last recording again.
    pub retry_tip: &'static str,
    /// What the input says while the microphone opens.
    pub opening: &'static str,
    /// What the input says while the model works.
    pub transcribing: &'static str,
    /// Toast: the recording held no speech.
    pub nothing_heard: &'static str,
    /// Toast: there is no microphone.
    pub no_microphone: &'static str,
    /// Toast: the system refused the microphone.
    pub mic_denied: &'static str,
    /// Toast: the system refused the microphone, on macOS, for Xade started from its app.
    pub mic_denied_mac: &'static str,
    /// Toast: the same, for Xade started from a terminal (the terminal app holds the permission).
    pub mic_denied_mac_terminal: &'static str,
    /// Toast: the microphone opened but no audio came from it (the device's name).
    pub no_signal: fn(&str) -> String,
    /// Toast: recording failed (the reason).
    pub capture_failed: fn(&str) -> String,
    /// Toast: transcription failed (the reason).
    pub transcribe_failed: fn(&str) -> String,
    /// Toast: another transcription is running or queued.
    pub busy: &'static str,
    /// Toast: the window the text was for is gone.
    pub target_gone: &'static str,
    /// Toast: the speech model could not be downloaded (the reason).
    pub download_failed: fn(&str) -> String,
    /// Title of the setup dialog.
    pub setup_title: &'static str,
    /// The setup dialog's note on privacy.
    pub local_note: &'static str,
    /// Heading of the engine part.
    pub engine_title: &'static str,
    /// The engine is installed (its path).
    pub engine_found: fn(&str) -> String,
    /// The engine is not installed.
    pub engine_missing: &'static str,
    /// How to install the engine on macOS.
    pub install_mac: &'static str,
    /// How to install the engine on Linux.
    pub install_linux: &'static str,
    /// How to install the engine on Windows.
    pub install_windows: &'static str,
    /// Starts the engine's download (its size in megabytes).
    pub install_engine: fn(u64) -> String,
    /// What the engine download is: pinned, verified, kept in Xade's own folder.
    pub engine_install_note: &'static str,
    /// Toast and dialog: the engine could not be installed (the reason).
    pub engine_install_failed: fn(&str) -> String,
    /// Looks for the engine and the models again.
    pub recheck: &'static str,
    /// Heading of the model part.
    pub models_title: &'static str,
    /// A model's size in megabytes.
    pub model_size: fn(u64) -> String,
    /// Describes the default model.
    pub hint_balanced: &'static str,
    /// Describes the largest model.
    pub hint_accurate: &'static str,
    /// Describes the smallest model.
    pub hint_light: &'static str,
    /// A model that is on disk.
    pub model_ready: &'static str,
    /// Starts a model's download.
    pub download: &'static str,
    /// A download's progress (megabytes so far, total).
    pub downloading: fn(u64, u64) -> String,
    /// Stops a download.
    pub cancel_download: &'static str,
    /// Heading of the language part.
    pub language_title: &'static str,
    /// The language choice that lets the model decide.
    pub language_auto: &'static str,
    /// Opens a file dialog for a model the user already has.
    pub use_file: &'static str,
    /// The model file in use, when it is not one of the presets (its path).
    pub custom_model: fn(&str) -> String,
    /// Heading of the microphone part.
    pub mic_title: &'static str,
    /// Says which device records and where to change it.
    pub mic_default_note: &'static str,
    /// The system's default input device (its name).
    pub mic_default: fn(&str) -> String,
    /// Starts the live microphone test.
    pub mic_test: &'static str,
    /// Ends the live microphone test.
    pub mic_test_stop: &'static str,
    /// While the microphone opens for the test.
    pub mic_opening: &'static str,
    /// The device a test opened (name, kHz, channels, sample format).
    pub mic_device: fn(&str, u32, u16, &str) -> String,
    /// Test status: no news yet.
    pub mic_listening: &'static str,
    /// Test status: audio arrives.
    pub mic_receiving: &'static str,
    /// Test status: audio arrives but all of it is zeros.
    pub mic_only_zeros: &'static str,
    /// Test status: the device never called back.
    pub mic_no_callbacks: &'static str,
    /// Test status: the audio stream failed (the reason).
    pub mic_error: fn(&str) -> String,
    /// Test status: the default input changed while testing.
    pub mic_device_changed: &'static str,
    /// Closes the setup dialog.
    pub done: &'static str,
    /// The Status row's name.
    pub status_name: &'static str,
    /// The Status row while the check runs.
    pub status_checking: &'static str,
    /// The Status row when all is in place.
    pub status_ready: &'static str,
    /// The Status row when the engine is missing.
    pub status_no_engine: &'static str,
    /// The Status row when no model is downloaded.
    pub status_no_model: &'static str,
    /// The Status row's button.
    pub status_setup: &'static str,
}

pub const EN: Strings = Strings {
    mic_tip: "Dictate",
    stop_tip: "Done \u{2014} transcribe",
    discard_tip: "Discard recording",
    cancel_tip: "Cancel transcription",
    retry_tip: "Transcribe the last recording again",
    opening: "Opening microphone\u{2026}",
    transcribing: "Transcribing locally\u{2026}",
    nothing_heard: "Nothing heard",
    no_microphone: "No microphone found",
    mic_denied: "Microphone access was denied. Allow it for Xade in your system's privacy settings.",
    mic_denied_mac: "Microphone access was denied. Allow Xade in System Settings \u{203a} Privacy & Security \u{203a} Microphone, or reset it with `tccutil reset Microphone com.github.juliomatcom.xade` and relaunch Xade.",
    mic_denied_mac_terminal: "Microphone access was denied. Xade was started from a terminal, so macOS asks for that terminal app's permission: allow it in System Settings \u{203a} Privacy & Security \u{203a} Microphone, then relaunch.",
    no_signal: |device| format!("No audio arrived from {device}. Check that it is connected and not muted, and that it is the default input in your system's Sound settings."),
    capture_failed: |reason| format!("Recording failed: {reason}"),
    transcribe_failed: |reason| format!("{reason}. Your recording is kept: use Retry."),
    busy: "Voice input is busy. Try again in a moment.",
    target_gone: "The text had nowhere to go: its window was closed.",
    download_failed: |reason| format!("Model download failed: {reason}"),
    setup_title: "Voice input",
    local_note: "100% local \u{2014} audio never leaves your machine, with no API keys or fees. Works offline; phone dictation stays on your local network.",
    engine_title: "Engine",
    engine_found: |path| format!("whisper-cli found: {path}"),
    engine_missing: "whisper-cli was not found.",
    install_mac: "Install it with: brew install whisper-cpp",
    install_linux: "Install whisper.cpp with your package manager (on Arch, from the AUR) so that whisper-cli is on your PATH.",
    install_windows: "Download a release from github.com/ggml-org/whisper.cpp, unzip it, and set voice.cli_path in settings.json to whisper-cli.exe.",
    install_engine: |mb| format!("Install speech engine ({mb} MB)"),
    engine_install_note: "Xade downloads a pinned whisper.cpp build, checks its checksum and keeps it in its own data folder.",
    engine_install_failed: |reason| format!("Could not install the speech engine: {reason}"),
    recheck: "Recheck",
    models_title: "Model",
    model_size: |mb| format!("{mb} MB"),
    hint_balanced: "Recommended",
    hint_accurate: "Most accurate; best with a GPU",
    hint_light: "Fastest, least accurate",
    model_ready: "Ready",
    download: "Download",
    downloading: |done, total| format!("{done} / {total} MB"),
    cancel_download: "Cancel",
    language_title: "Language",
    language_auto: "Detect automatically",
    use_file: "Use existing file\u{2026}",
    custom_model: |path| format!("Using {path}"),
    mic_title: "Microphone",
    mic_default_note: "Xade records from your system's default input device. To use another, change it in your system's Sound settings.",
    mic_default: |name| format!("Default input: {name}"),
    mic_test: "Test microphone",
    mic_test_stop: "Stop test",
    mic_opening: "Opening the microphone\u{2026}",
    mic_device: |name, rate, channels, format| {
        format!("{name} \u{b7} {} kHz \u{b7} {channels} ch \u{b7} {format}", f64::from(rate) / 1000.0)
    },
    mic_listening: "Listening\u{2026}",
    mic_receiving: "Receiving audio",
    mic_only_zeros: "Only zeros received",
    mic_no_callbacks: "No audio callbacks received from the device",
    mic_error: |reason| format!("Microphone error: {reason}"),
    mic_device_changed: "The system's default input changed. Stop the test and start it again to use the new one.",
    done: "Done",
    status_name: "Voice (whisper-cli)",
    status_checking: "Checking\u{2026}",
    status_ready: "Ready",
    status_no_engine: "whisper-cli not installed",
    status_no_model: "No model downloaded",
    status_setup: "Setup\u{2026}",
};
