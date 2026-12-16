# Voice input

Voice input dictates a prompt into the composer. Recording, transcription and storage all happen on your computer, using whisper.cpp's `whisper-cli`. The text is appended to the composer and is never sent on its own. Audio never leaves the device.

## Why local voice?

- **Private**: speech is transcribed on your computer by whisper.cpp, and audio never leaves the machine.
- **No API keys or fees**: there is no subscription and no per-minute charge.
- **Works offline** once the speech model is downloaded.
- **Phone dictation stays local**: Remote Relay dictation goes over your local network only, and the transcript returns to the phone only.
- **You choose the model**: use a preset or any ggml file on disk.

## Set up

The **Voice input** dialog looks for `whisper-cli`, the speech engine, in this order:

1. `voice.cli_path`, when it names a file.
2. `whisper-cli` next to Xade's own program (the copy the macOS app bundle ships).
3. Xade's own install, in `voice/runtime/` under Xade's data folder.
4. `whisper-cli` or `whisper-cpp` on PATH, plus `~/.local/bin`, `/opt/homebrew/bin` and `/usr/local/bin`.

- **macOS**: the engine is bundled inside the app. Nothing to install.
- **Linux and Windows**: click **Install speech engine** in the dialog. Xade downloads a pinned whisper.cpp release (b5907), checks its SHA-256 and stores it in `voice/runtime/`. You can also install whisper.cpp yourself (on Linux, with your package manager or from the AUR on Arch; on Windows, unzip a release and set `voice.cli_path` to `whisper-cli.exe`).
- **Models**: choosing a model when no engine is installed installs the engine first.

Click **Recheck** after installing by hand.

## Models

The dialog offers three multilingual ggml models. A model downloads only when you click **Download**, and its SHA-256 is verified.

| Model | Size | Hint |
|---|---|---|
| `small-q5_1` (default) | 190 MB | Balanced |
| `large-v3-turbo-q5_0` | 574 MB | Accurate |
| `base` | 148 MB | Light |

**Use existing file…** selects any ggml model on disk. `voice.model` holds the preset id or the file path.

## Record

- Click the mic and speak. Click **✓** (Done — transcribe) to transcribe, or **×** (Esc) to discard. Or press Cmd+Shift+M (Ctrl+Shift+M off macOS), the `toggle_voice` shortcut.
- Recording stops by itself after 5 minutes.
- Only one recording runs at a time across all windows.

| State | Composer shows |
|---|---|
| Empty, idle composer | Mic (hidden while a turn runs) |
| Opening | "Opening microphone…" |
| Recording | Red dot, timer, live waveform, **×** (discard, Esc), **✓** (Done — transcribe) |
| Transcribing | "Transcribing locally…", **×** (cancel, Esc) |
| Failed | **Retry** |

## Privacy

- The recording is a temporary WAV file that exists only while `whisper-cli` runs, then it is deleted.
- The last recording stays in memory so **Retry** works after a failure. It is gone when the app quits.

## Microphone

- The top-left menu has **Voice…**, which opens the **Voice input** dialog at any time.
- Its **Microphone** section shows the system's default input device. **Test microphone** shows the device name, sample rate, channels and format, a live level bar, and a live status: **Receiving audio**, **Only zeros received**, **No audio callbacks received from the device**, or **Listening…**.
- Xade always records from the system's default input. To change it, use the OS Sound settings.
- The test and the composer microphone never run at the same time.
- Multichannel interfaces (more than two channels) are recorded from their first channel.
- On macOS, **Only zeros received** means the system denied the microphone. If Xade was started from a terminal, the permission belongs to that terminal app. Otherwise, reset it with `tccutil reset Microphone com.github.juliomatcom.xade` and relaunch Xade.

## Microphone access

- **macOS**: asked on first use. The app is ad-hoc signed, so macOS may ask again after an update; allow it under **System Settings › Privacy & Security › Microphone**.
- **Linux**: needs the ALSA runtime library (`libasound2` or `alsa-lib`). PipeWire and PulseAudio systems use the ALSA plugin.
- **Windows**: **Settings › Privacy › Microphone** must allow desktop apps.

## From the phone

With voice set up on the desktop, the [Remote Relay](remote.md#voice-input-protocol-4) page shows the mic too. The phone sends its audio over the encrypted link, and the desktop returns only the text to the phone. Nothing reaches the desktop composer. If voice is not set up on the desktop, the phone shows "Set up Voice in Xade Desktop".

## Settings

| Key | Default | Meaning |
|---|---|---|
| `voice.cli_path` | `null` | Path to `whisper-cli`. `null` searches the folders above. |
| `voice.model` | `"small-q5_1"` | Model preset id, or the path of a ggml file. |
| `voice.language` | `"auto"` | `"auto"` or an ISO 639 code such as `"en"`. |

See [Settings](settings.md) for the full list.

## Troubleshooting

- **Nothing heard**: the recording was silent or came from the wrong input device. Check the system input device.
- **Microphone denied**: grant access as described above.
- **whisper-cli not found**: install it or set `voice.cli_path`, then click **Recheck**.
- **Slow transcription**: choose the Light model, or use a GPU build of whisper.cpp.
