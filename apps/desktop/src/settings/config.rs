//! User settings in `<data dir>/settings.json`: parsing, creation, live-reload polling and the
//! font and colors the file names. The color keys and defaults live in `theme.rs`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use egui::{FontData, FontDefinitions, FontFamily};
use serde_json::Value;

use xade_local::DEFAULT_DISABLED_TOOLS;

use crate::settings::keymap::{self, Keymap};
use crate::settings::theme::{Mode, Palette};

pub const DEFAULT_FONT_SIZE: f32 = 13.5;
/// The UI family shipped inside the app (Inter, SIL OFL) and the default `font_family`; it needs
/// no install.
pub const BUNDLED_FONT: &str = "Inter";
const INTER_DATA: &[u8] = include_bytes!("../../../../assets/fonts/Inter-Regular.ttf");
const INTER_SEMIBOLD_DATA: &[u8] = include_bytes!("../../../../assets/fonts/Inter-SemiBold.ttf");
/// The family of code and file windows (JetBrains Mono, SIL OFL), shipped too.
pub const MONO_FONT: &str = "JetBrains Mono";
pub const MONO_FONT_DATA: &[u8] =
    include_bytes!("../../../../assets/fonts/JetBrainsMono-Regular.ttf");
/// The glyphs `icons.rs` names (a Phosphor subset, MIT), at codepoints no text font uses.
const ICON_FONT: &str = "Xade Icons";
const ICON_FONT_DATA: &[u8] = include_bytes!("../../../../assets/fonts/XadeIcons.ttf");
const SEMIBOLD_FONT: &str = "Inter SemiBold";
const CHAT_FONT: &str = "Inter Chat";
/// A row of chat text in ems; Inter's own is 1.21.
const CHAT_ROW_EM: f32 = 1.45;
/// The prompt a fork asks the source provider to write its state hand-off with (shipped in the
/// app, copied to `DEFAULT_FORK_PROMPT_FILE` on first run).
pub const BUNDLED_FORK_PROMPT: &str = include_str!("../../../../assets/prompts/fork-handoff.md");
/// Where the prompt file lives by default, relative to the data dir.
pub const DEFAULT_FORK_PROMPT_FILE: &str = "prompts/fork-handoff.md";
/// The preamble after a fork's hand-off file that makes the new provider continue the
/// conversation instead of discussing the hand-off (same handling as the fork prompt).
pub const BUNDLED_FORK_RESUME_PROMPT: &str =
    include_str!("../../../../assets/prompts/fork-resume.md");
pub const DEFAULT_FORK_RESUME_PROMPT_FILE: &str = "prompts/fork-resume.md";
/// The note a new provider conversation starts with, so models know chat renders visuals (same
/// handling as the fork prompt).
pub const BUNDLED_RICH_OUTPUT_PROMPT: &str =
    include_str!("../../../../assets/prompts/rich-output.md");
pub const DEFAULT_RICH_OUTPUT_PROMPT_FILE: &str = "prompts/rich-output.md";
const MIN_FONT_SIZE: f32 = 9.0;
const MAX_FONT_SIZE: f32 = 28.0;
/// How often the file's mtime is checked.
pub const POLL: Duration = Duration::from_secs(2);

/// What sending while a turn runs does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SendMode {
    /// Hold the message and send it when the turn ends.
    #[default]
    Queue,
    /// Send it now; the CLI folds it into the running turn at the next tool boundary.
    Steer,
}

impl SendMode {
    pub fn other(self) -> SendMode {
        match self {
            SendMode::Queue => SendMode::Steer,
            SendMode::Steer => SendMode::Queue,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The interface font, a bundled family or an installed one; `None` (never parsed from the
    /// file) keeps egui's default.
    pub font_family: Option<String>,
    /// The font of code and file windows: a bundled family or an installed one.
    pub code_font_family: String,
    pub font_size: f32,
    pub send_while_running: SendMode,
    /// When true, plain Enter sends the prompt and Shift+Enter inserts a newline.
    pub send_on_enter: bool,
    /// Whether the status bar shows the frame rate.
    pub show_fps: bool,
    /// Whether file windows mark every space and tab (`theme.whitespace` colors them).
    pub show_whitespace: bool,
    /// Whether file windows wrap long lines instead of scrolling sideways.
    pub word_wrap: bool,
    /// Whether the session text box breaks long words anywhere (CSS `word-break: break-all`).
    pub input_break_all: bool,
    /// Whether a plain launch reopens the windows left open (they are saved only while true).
    pub restore_windows: bool,
    /// Memory that sessions share, kept in `memory/` beside this file.
    pub shared_memory: bool,
    /// `local_ai.disabled_tools`: tools new Local AI sessions deny so the agent's prompt stays
    /// small (OpenCode permission actions, `*` allowed). Absent or `null` is
    /// `xade_local::DEFAULT_DISABLED_TOOLS`; `[]` denies nothing. Never reaches the OpenCode
    /// provider.
    pub local_ai_disabled_tools: Vec<String>,
    /// File with the prompt a fork asks the source provider; relative to the data dir unless
    /// absolute.
    pub fork_handoff_prompt: PathBuf,
    /// File with the preamble a fork's first prompt ends its hand-off with; same path rules.
    pub fork_resume_prompt: PathBuf,
    /// File with the rich output note; same path rules, `None` sends none.
    pub rich_output_prompt: Option<PathBuf>,
    pub shortcuts: Arc<Keymap>,
    /// Which preset is shown.
    pub theme_mode: Mode,
    /// The `theme` block: the dark preset's hex colors by name; missing ones keep their defaults.
    pub theme: Palette,
    /// The `theme_light` block: the same for the light preset.
    pub theme_light: Palette,
}

impl Config {
    /// The colors of the preset in use.
    pub fn palette(&self) -> &Palette {
        match self.theme_mode {
            Mode::Dark => &self.theme,
            Mode::Light => &self.theme_light,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            font_family: Some(BUNDLED_FONT.to_string()),
            code_font_family: MONO_FONT.to_string(),
            font_size: DEFAULT_FONT_SIZE,
            send_while_running: SendMode::default(),
            send_on_enter: true,
            show_fps: false,
            show_whitespace: true,
            word_wrap: true,
            input_break_all: true,
            restore_windows: true,
            shared_memory: true,
            local_ai_disabled_tools: DEFAULT_DISABLED_TOOLS
                .iter()
                .map(|t| t.to_string())
                .collect(),
            fork_handoff_prompt: PathBuf::from(DEFAULT_FORK_PROMPT_FILE),
            fork_resume_prompt: PathBuf::from(DEFAULT_FORK_RESUME_PROMPT_FILE),
            rich_output_prompt: Some(PathBuf::from(DEFAULT_RICH_OUTPUT_PROMPT_FILE)),
            shortcuts: Arc::default(),
            theme_mode: Mode::default(),
            theme: Palette::default(),
            theme_light: Palette::preset(Mode::Light),
        }
    }
}

impl Config {
    /// Parses schema v1. Missing keys keep their defaults, unknown keys are ignored and
    /// `font_size` is clamped; anything else invalid (including a bad `shortcuts` block) is an
    /// error.
    pub fn parse(text: &str) -> Result<Config, String> {
        let value: Value = serde_json::from_str(text).map_err(|e| format!("invalid JSON ({e})"))?;
        let obj = value.as_object().ok_or("expected a JSON object")?;
        let mut cfg = Config::default();
        // A font key left out, or null, keeps its default.
        let family = |key| match obj.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_string())),
            Some(_) => Err(format!("{key} must be null or a family name")),
        };
        if let Some(name) = family("font_family")? {
            cfg.font_family = Some(name);
        }
        if let Some(name) = family("code_font_family")? {
            cfg.code_font_family = name;
        }
        match obj.get("font_size") {
            None => {}
            Some(Value::Number(n)) => {
                let size = n.as_f64().ok_or("font_size must be a number")? as f32;
                cfg.font_size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
            }
            Some(_) => return Err("font_size must be a number".into()),
        }
        match obj.get("send_while_running").and_then(Value::as_str) {
            None if !obj.contains_key("send_while_running") => {}
            Some("queue") => cfg.send_while_running = SendMode::Queue,
            Some("steer") => cfg.send_while_running = SendMode::Steer,
            _ => return Err("send_while_running must be \"queue\" or \"steer\"".into()),
        }
        match obj.get("send_on_enter") {
            None => {}
            Some(Value::Bool(b)) => cfg.send_on_enter = *b,
            Some(_) => return Err("send_on_enter must be true or false".into()),
        }
        match obj.get("show_fps") {
            None => {}
            Some(Value::Bool(b)) => cfg.show_fps = *b,
            Some(_) => return Err("show_fps must be true or false".into()),
        }
        match obj.get("show_whitespace") {
            None => {}
            Some(Value::Bool(b)) => cfg.show_whitespace = *b,
            Some(_) => return Err("show_whitespace must be true or false".into()),
        }
        match obj.get("word_wrap") {
            None => {}
            Some(Value::Bool(b)) => cfg.word_wrap = *b,
            Some(_) => return Err("word_wrap must be true or false".into()),
        }
        match obj.get("input_break_all") {
            None => {}
            Some(Value::Bool(b)) => cfg.input_break_all = *b,
            Some(_) => return Err("input_break_all must be true or false".into()),
        }
        match obj.get("restore_windows") {
            None => {}
            Some(Value::Bool(b)) => cfg.restore_windows = *b,
            Some(_) => return Err("restore_windows must be true or false".into()),
        }
        match obj.get("shared_memory") {
            None => {}
            Some(Value::Bool(b)) => cfg.shared_memory = *b,
            Some(_) => return Err("shared_memory must be true or false".into()),
        }
        match obj.get("local_ai") {
            None | Some(Value::Null) => {}
            Some(Value::Object(block)) => match block.get("disabled_tools") {
                None | Some(Value::Null) => {}
                Some(Value::Array(items)) => {
                    let tool = |v: &Value| match v {
                        Value::String(t) if !t.trim().is_empty() => Ok(t.trim().to_string()),
                        _ => Err("local_ai.disabled_tools must be a list of tool names"),
                    };
                    cfg.local_ai_disabled_tools =
                        items.iter().map(tool).collect::<Result<_, _>>()?;
                }
                Some(_) => {
                    return Err("local_ai.disabled_tools must be a list of tool names".into())
                }
            },
            Some(_) => return Err("local_ai must be a block of settings".into()),
        }
        match obj.get("fork_handoff_prompt") {
            None => {}
            Some(Value::String(s)) if !s.trim().is_empty() => {
                cfg.fork_handoff_prompt = PathBuf::from(s.trim());
            }
            Some(_) => return Err("fork_handoff_prompt must be a file path".into()),
        }
        match obj.get("fork_resume_prompt") {
            None => {}
            Some(Value::String(s)) if !s.trim().is_empty() => {
                cfg.fork_resume_prompt = PathBuf::from(s.trim());
            }
            Some(_) => return Err("fork_resume_prompt must be a file path".into()),
        }
        match obj.get("rich_output_prompt") {
            None => {}
            Some(Value::Null) => cfg.rich_output_prompt = None,
            Some(Value::String(s)) => {
                let file = s.trim();
                cfg.rich_output_prompt = (!file.is_empty()).then(|| PathBuf::from(file));
            }
            Some(_) => return Err("rich_output_prompt must be null or a file path".into()),
        }
        match obj.get("shortcuts") {
            None => {}
            Some(Value::Object(map)) => cfg.shortcuts = Arc::new(Keymap::parse(map)?),
            Some(_) => return Err("shortcuts must be an object".into()),
        }
        match obj.get("theme_mode") {
            None => {}
            Some(v) => {
                cfg.theme_mode = Mode::ALL
                    .into_iter()
                    .find(|m| v.as_str() == Some(m.key()))
                    .ok_or("theme_mode must be \"dark\" or \"light\"")?;
            }
        }
        match obj.get("theme") {
            // A string was an old, unused key; it is ignored.
            None | Some(Value::String(_)) => {}
            Some(Value::Object(map)) => cfg.theme = Palette::parse(Mode::Dark, map)?,
            Some(_) => return Err("theme must be an object of hex colors".into()),
        }
        match obj.get("theme_light") {
            None => {}
            Some(Value::Object(map)) => cfg.theme_light = Palette::parse(Mode::Light, map)?,
            Some(_) => return Err("theme_light must be an object of hex colors".into()),
        }
        Ok(cfg)
    }
}

/// The settings file; a pre-rename `config.json` is moved to it when `settings.json` is absent.
pub fn path(data_dir: &Path) -> PathBuf {
    let new = data_dir.join("settings.json");
    let old = data_dir.join("config.json");
    if old.exists() && !new.exists() {
        match std::fs::rename(&old, &new) {
            Ok(()) => tracing::info!("config.json renamed to settings.json"),
            Err(e) => tracing::warn!(error = %e, "could not rename config.json"),
        }
    }
    new
}

/// The settings file as first written: every key with its default value, related keys together and
/// the nested blocks last.
fn defaults_json() -> String {
    fn value(v: impl Into<Value>) -> String {
        v.into().to_string()
    }
    let shortcuts = keymap::default_shortcuts();
    json_object([
        ("font_family", value(BUNDLED_FONT)),
        ("code_font_family", value(MONO_FONT)),
        ("font_size", value(DEFAULT_FONT_SIZE)),
        ("show_whitespace", value(true)),
        ("word_wrap", value(true)),
        ("show_fps", value(false)),
        ("restore_windows", value(true)),
        ("shared_memory", value(true)),
        ("input_break_all", value(true)),
        ("send_on_enter", value(true)),
        ("send_while_running", value("queue")),
        ("rich_output_prompt", value(DEFAULT_RICH_OUTPUT_PROMPT_FILE)),
        ("fork_handoff_prompt", value(DEFAULT_FORK_PROMPT_FILE)),
        ("fork_resume_prompt", value(DEFAULT_FORK_RESUME_PROMPT_FILE)),
        ("theme_mode", value(Mode::default().key())),
        (
            "local_ai",
            json_object([(
                "disabled_tools",
                value(Value::from(DEFAULT_DISABLED_TOOLS.to_vec())),
            )]),
        ),
        (
            "shortcuts",
            json_object(shortcuts.into_iter().map(|(k, v)| (k, value(v)))),
        ),
        (Mode::Dark.block(), colors_json(Mode::Dark)),
        (Mode::Light.block(), colors_json(Mode::Light)),
    ])
}

/// `mode`'s default colors as the block settings.json holds them.
fn colors_json(mode: Mode) -> String {
    let entries = Palette::default_entries(mode);
    json_object(
        entries
            .into_iter()
            .map(|(key, hex)| (key, Value::from(hex).to_string())),
    )
}

/// `text`, a settings file, with the fonts and both color blocks at today's defaults; everything
/// else stays as written. A key the file lacks already means the default; the update's new keys
/// are also written beside a related one, where they can be found.
pub fn reset_appearance(text: &str) -> Result<String, String> {
    serde_json::from_str::<serde_json::Map<String, Value>>(text)
        .map_err(|e| format!("settings.json is invalid ({e})"))?;
    // Indented as a value of the top-level object.
    let block = |mode| colors_json(mode).replace('\n', "\n  ");
    let defaults = [
        ("font_family", Value::from(BUNDLED_FONT).to_string()),
        ("code_font_family", Value::from(MONO_FONT).to_string()),
        (Mode::Dark.block(), block(Mode::Dark)),
        (Mode::Light.block(), block(Mode::Light)),
    ];
    let mut out = defaults
        .iter()
        .fold(text.to_string(), |text, (key, value)| {
            replace_values(&text, key, value)
        });
    let new_keys = [
        ("code_font_family", Value::from(MONO_FONT), "font_family"),
        ("word_wrap", Value::from(true), "show_whitespace"),
    ];
    for (key, value, beside) in new_keys {
        if top_level_values(&out, key).is_empty() {
            if let Some(span) = top_level_values(&out, beside).pop() {
                out.insert_str(span.end, &format!(",\n  \"{key}\": {value}"));
            }
        }
    }
    Ok(out)
}

/// `text`, a valid JSON object, with every value of the top-level `key` replaced by `value`.
fn replace_values(text: &str, key: &str, value: &str) -> String {
    let mut out = text.to_string();
    // Back to front, so earlier spans keep their positions.
    for span in top_level_values(text, key).into_iter().rev() {
        out.replace_range(span, value);
    }
    out
}

/// A pretty-printed object that keeps the order given (a `serde_json::Value` object sorts its
/// keys). Each value is already JSON text.
fn json_object<'a>(entries: impl IntoIterator<Item = (&'a str, String)>) -> String {
    let lines: Vec<String> = entries
        .into_iter()
        .map(|(key, value)| {
            // JSON strings hold no raw newline, so this only indents nested lines.
            let value = value.replace('\n', "\n  ");
            format!("  {}: {value}", Value::from(key))
        })
        .collect();
    format!("{{\n{}\n}}", lines.join(",\n"))
}

/// Creates the default prompt files from the bundled text unless they already exist (an
/// edited or deleted-and-recreated file is never overwritten). Blocking.
pub fn ensure_default_prompts(data_dir: &Path) {
    for (file, text) in [
        (DEFAULT_FORK_PROMPT_FILE, BUNDLED_FORK_PROMPT),
        (DEFAULT_FORK_RESUME_PROMPT_FILE, BUNDLED_FORK_RESUME_PROMPT),
        (DEFAULT_RICH_OUTPUT_PROMPT_FILE, BUNDLED_RICH_OUTPUT_PROMPT),
    ] {
        let path = data_dir.join(file);
        let made = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
            })
            .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
        match made {
            Ok(()) => tracing::info!(file, "prompt file created"),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => tracing::warn!(error = %e, file, "could not create a prompt file"),
        }
    }
}

/// The fork prompt in `path`, or the bundled one plus a warning when it is missing, empty or
/// unreadable. Blocking.
pub fn read_fork_prompt(path: Option<&Path>) -> (String, Option<String>) {
    read_prompt(path, BUNDLED_FORK_PROMPT, "Fork prompt")
}

/// The fork resume preamble in `path`, with the same fallback as `read_fork_prompt`. Blocking.
pub fn read_fork_resume_prompt(path: Option<&Path>) -> (String, Option<String>) {
    read_prompt(path, BUNDLED_FORK_RESUME_PROMPT, "Fork resume prompt")
}

/// The rich output note in `path`, `None` when the file is blank. A missing or unreadable one
/// falls back like `read_fork_prompt`. Blocking.
pub fn read_rich_output_prompt(path: &Path) -> (Option<String>, Option<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let text = text.trim();
            ((!text.is_empty()).then(|| text.to_string()), None)
        }
        Err(e) => (
            Some(BUNDLED_RICH_OUTPUT_PROMPT.trim().to_string()),
            Some(format!(
                "Rich output prompt {} cannot be read ({e}); using the bundled one",
                path.display()
            )),
        ),
    }
}

fn read_prompt(path: Option<&Path>, bundled: &str, what: &str) -> (String, Option<String>) {
    let Some(path) = path else {
        return (bundled.to_string(), None);
    };
    let why = match std::fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => return (text, None),
        Ok(_) => "is empty".to_string(),
        Err(e) => format!("cannot be read ({e})"),
    };
    (
        bundled.to_string(),
        Some(format!(
            "{what} {} {why}; using the bundled one",
            path.display()
        )),
    )
}

/// Replaces `path` with the defaults, keeping the old file as `<name>.bak`. The live reload
/// applies them.
pub fn restore_defaults(path: &Path) -> Result<(), String> {
    if path.exists() {
        let mut bak = path.as_os_str().to_owned();
        bak.push(".bak");
        std::fs::copy(path, &bak).map_err(|e| format!("could not back up settings ({e})"))?;
    }
    std::fs::write(path, defaults_json() + "\n")
        .map_err(|e| format!("could not write settings ({e})"))
}

/// Sets `theme_mode` in the settings file, leaving the rest of its text as written. A file that
/// is not a JSON object is left alone. Blocking.
pub fn save_theme_mode(path: &Path, mode: Mode) -> Result<(), String> {
    // The write replaces the file, so a symlinked settings.json is followed first.
    let path = std::fs::canonicalize(path).map_err(|e| format!("cannot read settings ({e})"))?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read settings ({e})"))?;
    let next = with_string_key(&text, "theme_mode", mode.key())?;
    crate::workspace::editor::write_atomic(&path, &next)
        .map_err(|e| format!("could not write settings ({e})"))
}

/// `text`, a JSON object, with the top-level `key` set to the string `value`: an existing value is
/// replaced where it is (every one, if the key repeats), else the key is added first.
fn with_string_key(text: &str, key: &str, value: &str) -> Result<String, String> {
    let object: serde_json::Map<String, Value> =
        serde_json::from_str(text).map_err(|e| format!("settings.json is invalid ({e})"))?;
    let quoted = Value::from(value).to_string();
    if !top_level_values(text, key).is_empty() {
        return Ok(replace_values(text, key, &quoted));
    }
    let mut out = text.to_string();
    let open = text.find('{').ok_or("settings.json is not an object")? + 1;
    let comma = if object.is_empty() { "\n" } else { "," };
    out.insert_str(open, &format!("\n  {}: {quoted}{comma}", Value::from(key)));
    Ok(out)
}

/// Where the values of the top-level `key` sit in `text`, which must be a valid JSON object.
fn top_level_values(text: &str, key: &str) -> Vec<std::ops::Range<usize>> {
    let bytes = text.as_bytes();
    let skip_space = |mut i: usize| {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        i
    };
    let mut found = Vec::new();
    let (mut depth, mut i) = (0usize, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            b'"' => {
                let end = string_end(bytes, i);
                let colon = skip_space(end);
                if depth == 1
                    && bytes.get(colon) == Some(&b':')
                    && serde_json::from_str::<String>(&text[i..end]).is_ok_and(|k| k == key)
                {
                    let start = skip_space(colon + 1);
                    let mut values =
                        serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
                    if values.next().is_some_and(|v| v.is_ok()) {
                        found.push(start..start + values.byte_offset());
                        i = start + values.byte_offset();
                        continue;
                    }
                }
                i = end;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    found
}

/// The index just past the string starting at `bytes[start]` (a quote).
fn string_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// Reads `path`, writing the defaults first when it does not exist. A bad file yields the
/// defaults and the reason.
pub fn load(path: &Path) -> (Config, Option<String>) {
    if !path.exists() {
        let defaults = defaults_json();
        if let Err(e) = std::fs::write(path, defaults + "\n") {
            tracing::warn!(error = %e, "could not write settings.json");
        }
        return (Config::default(), None);
    }
    let parsed = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read ({e})"))
        .and_then(|text| Config::parse(&text));
    match parsed {
        Ok(cfg) => (cfg, None),
        Err(reason) => {
            tracing::warn!(%reason, "settings.json ignored");
            (Config::default(), Some(format!("settings.json: {reason}")))
        }
    }
}

/// Schedules checks of the file's mtime, at most one per `POLL`; the stat itself is the
/// caller's to run off the UI thread.
pub struct Watch {
    path: PathBuf,
    mtime: Option<SystemTime>,
    checked: Instant,
    in_flight: bool,
}

impl Watch {
    pub fn new(path: PathBuf) -> Self {
        let mtime = mtime(&path);
        Watch {
            path,
            mtime,
            checked: Instant::now(),
            in_flight: false,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether a check should start now: one per `POLL`, none while another is in flight.
    pub fn due(&mut self, now: Instant) -> bool {
        if self.in_flight || now.saturating_duration_since(self.checked) < POLL {
            return false;
        }
        self.checked = now;
        self.in_flight = true;
        true
    }

    /// The mtime the last finished check saw.
    pub fn known(&self) -> Option<SystemTime> {
        self.mtime
    }

    /// Records a finished check's mtime and allows the next one.
    pub fn landed(&mut self, mtime: Option<SystemTime>) {
        self.mtime = mtime;
        self.in_flight = false;
    }
}

pub(crate) fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The family of titles and headings: SemiBold when the UI font is the bundled one.
pub fn semibold_family() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// The family of chat messages: the UI font, with a taller row when it is the bundled one.
pub fn chat_family() -> FontFamily {
    FontFamily::Name("chat".into())
}

/// The app's fonts with `family` as the UI font (`None` keeps egui's) and `code` as the
/// monospace one, each bundled or installed. Icons and the extra families are in every result,
/// so a family that cannot be loaded still leaves a usable set, returned with the reason.
pub fn font_definitions(family: Option<&str>, code: &str) -> (FontDefinitions, Option<String>) {
    let mut defs = FontDefinitions::default();
    add_font(&mut defs, ICON_FONT, FontData::from_static(ICON_FONT_DATA));
    add_text_font(&mut defs, MONO_FONT, FontData::from_static(MONO_FONT_DATA));
    // The installed fonts, scanned only when a family is not bundled.
    let mut installed = None;
    let mut errors = Vec::new();
    let mut load = |defs: &mut FontDefinitions, key: &str, family: &str| {
        load_family(defs, &mut installed, family)
            .map_err(|e| errors.push(format!("{key}: {e}")))
            .ok()
    };
    let primary = family.and_then(|f| load(&mut defs, "font_family", f));
    let code = load(&mut defs, "code_font_family", code).unwrap_or_else(|| MONO_FONT.to_string());
    let mut egui_family = |family| defs.families.remove(&family).unwrap_or_default();
    let egui_text = egui_family(FontFamily::Proportional);
    let egui_code = egui_family(FontFamily::Monospace);
    let text = chain(primary.as_deref(), &egui_text);
    let (mut semibold, mut chat) = (text.clone(), text.clone());
    if primary.as_deref() == Some(BUNDLED_FONT) {
        add_text_font(
            &mut defs,
            SEMIBOLD_FONT,
            FontData::from_static(INTER_SEMIBOLD_DATA),
        );
        semibold = chain(Some(SEMIBOLD_FONT), &egui_text);
        if let Some(data) = with_row_height(INTER_DATA, CHAT_ROW_EM) {
            add_text_font(&mut defs, CHAT_FONT, FontData::from_owned(data));
            chat = chain(Some(CHAT_FONT), &egui_text);
        }
    }
    defs.families
        .insert(FontFamily::Monospace, chain(Some(&code), &egui_code));
    defs.families.insert(FontFamily::Proportional, text);
    defs.families.insert(semibold_family(), semibold);
    defs.families.insert(chat_family(), chat);
    let error = (!errors.is_empty()).then(|| errors.join("; "));
    (defs, error)
}

/// The fonts of a family: `first` (else the first of `base`), whose metrics make the rows, then
/// the icons, JetBrains Mono for the symbols a font lacks, and the rest of `base`.
fn chain(first: Option<&str>, base: &[String]) -> Vec<String> {
    let mut rest = base.iter().map(String::as_str);
    let first = first.or_else(|| rest.next());
    let mut out: Vec<String> = Vec::new();
    for name in first.into_iter().chain([ICON_FONT, MONO_FONT]).chain(rest) {
        if !out.iter().any(|have| have == name) {
            out.push(name.to_string());
        }
    }
    out
}

fn add_font(defs: &mut FontDefinitions, name: &str, data: FontData) {
    defs.font_data
        .insert(name.to_string(), std::sync::Arc::new(data));
}

/// Adds a text font with horizontal + vertical pixel-grid hinting so stems stay crisp.
fn add_text_font(defs: &mut FontDefinitions, name: &str, mut data: FontData) {
    use egui::epaint::text::{HintingTarget, SmoothHinting};
    data.tweak.hinting_target = HintingTarget::Smooth(SmoothHinting {
        light: false,
        symmetric_rendering: false,
        preserve_linear_metrics: false,
    });
    add_font(defs, name, data);
}

/// Adds `family`'s data to `defs` and returns the name it is listed under.
fn load_family(
    defs: &mut FontDefinitions,
    installed: &mut Option<fontdb::Database>,
    family: &str,
) -> Result<String, String> {
    if family.eq_ignore_ascii_case(BUNDLED_FONT) {
        add_text_font(defs, BUNDLED_FONT, FontData::from_static(INTER_DATA));
        return Ok(BUNDLED_FONT.to_string());
    }
    if family.eq_ignore_ascii_case(MONO_FONT) {
        return Ok(MONO_FONT.to_string());
    }
    let db = installed.get_or_insert_with(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db
    });
    let name = canonical_family(db, family).unwrap_or_else(|| family.to_string());
    let query = fontdb::Query {
        families: &[fontdb::Family::Name(&name)],
        ..Default::default()
    };
    let id = db
        .query(&query)
        .ok_or_else(|| format!("font \"{family}\" is not installed"))?;
    let (bytes, index) = db
        .with_face_data(id, |data, index| (data.to_vec(), index))
        .ok_or_else(|| format!("font \"{family}\" could not be read"))?;
    let mut data = FontData::from_owned(bytes);
    data.index = index;
    tracing::info!(family, "font resolved");
    add_text_font(defs, family, data);
    Ok(family.to_string())
}

/// A copy of the TrueType font `data` whose line gap makes a row `ems` tall: egui takes the row
/// height from the font alone. `None` when the tables are not where a font keeps them.
fn with_row_height(data: &[u8], ems: f32) -> Option<Vec<u8>> {
    let word = |at: usize| Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let signed = |at: usize| word(at).map(|v| i32::from(v as i16));
    let table = |tag: &[u8]| {
        (0..usize::from(word(4)?)).find_map(|i| {
            let record = data.get(12 + 16 * i..28 + 16 * i)?;
            let offset = u32::from_be_bytes(record.get(8..12)?.try_into().ok()?);
            (record.get(..4)? == tag).then_some(offset as usize)
        })
    };
    let row = (f32::from(word(table(b"head")? + 18)?) * ems).round() as i32;
    let mut out = data.to_vec();
    // `hhea`, then the typographic metrics of `OS/2`: (table, ascender, descender, line gap).
    for (tag, ascender, descender, gap) in [(b"hhea", 4, 6, 8), (b"OS/2", 68, 70, 72)] {
        let at = table(tag)?;
        let line_gap = row - (signed(at + ascender)? - signed(at + descender)?);
        let bytes = i16::try_from(line_gap.max(0)).ok()?.to_be_bytes();
        out.get_mut(at + gap..at + gap + 2)?.copy_from_slice(&bytes);
    }
    Some(out)
}

/// The database's spelling of `family`, matched ignoring case.
fn canonical_family(db: &fontdb::Database, family: &str) -> Option<String> {
    db.faces()
        .flat_map(|f| f.families.iter())
        .find(|(name, _)| name.eq_ignore_ascii_case(family))
        .map(|(name, _)| name.clone())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn theme_block_overrides_colors_and_a_bad_one_is_an_error() {
        let cfg = Config::parse(r##"{"theme":{"bg_window":"#342c2c"}}"##).unwrap();
        assert_eq!(
            cfg.theme.bg_window,
            egui::Color32::from_rgb(0x34, 0x2c, 0x2c)
        );
        assert!(Config::parse(r##"{"theme":{"bg_window":"nope"}}"##)
            .unwrap_err()
            .contains("theme.bg_window"));
        assert!(Config::parse(r#"{"theme":5}"#).is_err());
        assert_eq!(
            Config::parse(&defaults_json()).unwrap(),
            Config::default(),
            "the file as first written means the defaults"
        );
    }

    #[test]
    fn first_written_file_keeps_related_keys_together_and_blocks_last() {
        let text = defaults_json();
        let at = |key: &str| text.find(&format!("\n  \"{key}\":")).unwrap();
        assert!(at("font_family") < at("code_font_family"));
        assert!(at("code_font_family") < at("font_size"));
        assert!(at("send_on_enter") < at("send_while_running"));
        assert!(at("fork_resume_prompt") < at("shortcuts"));
        assert!(at("shortcuts") < at("theme"));
        let nested = |key: &str| text.find(&format!("\n    \"{key}\":")).unwrap();
        assert!(nested("new_session") < nested("new_file"));
        assert!(nested("bg_app") < nested("accent"));
    }

    #[test]
    fn defaults_partial_and_unknown_keys() {
        assert_eq!(Config::parse("{}").unwrap(), Config::default());
        let full = Config::parse(r#"{"font_family":"Menlo","font_size":16}"#).unwrap();
        assert_eq!(full.font_family.as_deref(), Some("Menlo"));
        assert_eq!(full.font_size, 16.0);
        let partial = Config::parse(r#"{"font_size":15,"theme":"light","extra":[1]}"#).unwrap();
        assert_eq!(partial.font_family.as_deref(), Some(BUNDLED_FONT));
        assert_eq!(partial.font_size, 15.0);
        let null = Config::parse(r#"{"font_family":null}"#).unwrap();
        assert_eq!(null, Config::default());
    }

    #[test]
    fn send_while_running_defaults_to_queue_and_rejects_unknown_values() {
        assert_eq!(Config::default().send_while_running, SendMode::Queue);
        let steer = Config::parse(r#"{"send_while_running":"steer"}"#).unwrap();
        assert_eq!(steer.send_while_running, SendMode::Steer);
        assert_eq!(steer.send_while_running.other(), SendMode::Queue);
        assert!(Config::parse(r#"{"send_while_running":"now"}"#).is_err());
        assert!(Config::parse(r#"{"send_while_running":null}"#).is_err());
    }

    #[test]
    fn send_on_enter_defaults_to_true_and_must_be_a_bool() {
        assert!(Config::default().send_on_enter);
        assert!(
            !Config::parse(r#"{"send_on_enter":false}"#)
                .unwrap()
                .send_on_enter
        );
        assert!(Config::parse(r#"{"send_on_enter":"yes"}"#).is_err());
        assert!(Config::parse(r#"{"send_on_enter":null}"#).is_err());
    }

    #[test]
    fn show_fps_defaults_to_false_and_must_be_a_bool() {
        assert!(!Config::default().show_fps);
        assert!(Config::parse(r#"{"show_fps":true}"#).unwrap().show_fps);
        assert!(Config::parse(r#"{"show_fps":"no"}"#).is_err());
        assert!(Config::parse(r#"{"show_fps":null}"#).is_err());
    }

    #[test]
    fn input_break_all_defaults_to_true_and_must_be_a_bool() {
        assert!(Config::default().input_break_all);
        assert!(
            !Config::parse(r#"{"input_break_all":false}"#)
                .unwrap()
                .input_break_all
        );
        assert!(Config::parse(r#"{"input_break_all":"yes"}"#).is_err());
    }

    #[test]
    fn show_whitespace_defaults_to_true_and_must_be_a_bool() {
        assert!(Config::default().show_whitespace);
        assert!(
            !Config::parse(r#"{"show_whitespace":false}"#)
                .unwrap()
                .show_whitespace
        );
        assert!(Config::parse(r#"{"show_whitespace":1}"#).is_err());
        assert!(Config::parse(r#"{"show_whitespace":null}"#).is_err());
    }

    #[test]
    fn word_wrap_defaults_to_true_and_must_be_a_bool() {
        assert!(Config::default().word_wrap);
        assert!(!Config::parse(r#"{"word_wrap":false}"#).unwrap().word_wrap);
        assert!(Config::parse(r#"{"word_wrap":1}"#).is_err());
        assert!(Config::parse(r#"{"word_wrap":null}"#).is_err());
    }

    #[test]
    fn shared_memory_defaults_to_true_and_must_be_a_bool() {
        assert!(Config::default().shared_memory);
        assert!(
            !Config::parse(r#"{"shared_memory":false}"#)
                .unwrap()
                .shared_memory
        );
        assert!(Config::parse(r#"{"shared_memory":"no"}"#).is_err());
        assert!(Config::parse(r#"{"shared_memory":null}"#).is_err());
    }

    #[test]
    fn local_ai_disabled_tools_default_when_absent_or_null_and_can_be_emptied() {
        let default = Config::default().local_ai_disabled_tools;
        assert_eq!(default, DEFAULT_DISABLED_TOOLS);
        for text in [
            "{}",
            r#"{"local_ai":null}"#,
            r#"{"local_ai":{}}"#,
            r#"{"local_ai":{"disabled_tools":null}}"#,
            // Only the block counts: a top-level key of that name is an unknown key.
            r#"{"disabled_tools":["x"],"local_disabled_tools":["x"]}"#,
        ] {
            assert_eq!(
                Config::parse(text).unwrap().local_ai_disabled_tools,
                default
            );
        }
        let own = Config::parse(r#"{"local_ai":{"disabled_tools":[" webfetch ","mcp*"]}}"#);
        assert_eq!(own.unwrap().local_ai_disabled_tools, ["webfetch", "mcp*"]);
        let none = Config::parse(r#"{"local_ai":{"disabled_tools":[]}}"#).unwrap();
        assert!(none.local_ai_disabled_tools.is_empty());
        for bad in [
            r#"{"local_ai":"x"}"#,
            r#"{"local_ai":[]}"#,
            r#"{"local_ai":{"disabled_tools":"webfetch"}}"#,
            r#"{"local_ai":{"disabled_tools":[1]}}"#,
            r#"{"local_ai":{"disabled_tools":[""]}}"#,
            r#"{"local_ai":{"disabled_tools":{}}}"#,
        ] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn restore_windows_defaults_to_true_and_must_be_a_bool() {
        assert!(Config::default().restore_windows);
        assert!(
            !Config::parse(r#"{"restore_windows":false}"#)
                .unwrap()
                .restore_windows
        );
        assert!(Config::parse(r#"{"restore_windows":"no"}"#).is_err());
        assert!(Config::parse(r#"{"restore_windows":null}"#).is_err());
    }

    #[test]
    fn fork_handoff_prompt_defaults_to_the_data_dir_file_and_must_be_a_path() {
        assert_eq!(
            Config::default().fork_handoff_prompt,
            PathBuf::from("prompts/fork-handoff.md")
        );
        let cfg = Config::parse(r#"{"fork_handoff_prompt":"/tmp/mine.md"}"#).unwrap();
        assert_eq!(cfg.fork_handoff_prompt, PathBuf::from("/tmp/mine.md"));
        for bad in [
            r#"{"fork_handoff_prompt":""}"#,
            r#"{"fork_handoff_prompt":3}"#,
        ] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_default_fork_prompt_is_created_once_and_never_overwritten() {
        let dir = temp_dir();
        ensure_default_prompts(&dir);
        let file = dir.join(DEFAULT_FORK_PROMPT_FILE);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), BUNDLED_FORK_PROMPT);
        std::fs::write(&file, "mine").unwrap();
        ensure_default_prompts(&dir);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
        assert_eq!(read_fork_prompt(Some(&file)), ("mine".to_string(), None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_empty_or_unreadable_fork_prompt_falls_back_with_a_warning() {
        let dir = temp_dir();
        let missing = dir.join("none.md");
        let (text, warning) = read_fork_prompt(Some(&missing));
        assert_eq!(text, BUNDLED_FORK_PROMPT);
        assert!(warning.unwrap().contains("cannot be read"));
        let empty = dir.join("empty.md");
        std::fs::write(&empty, " \n").unwrap();
        let (text, warning) = read_fork_prompt(Some(&empty));
        assert_eq!(text, BUNDLED_FORK_PROMPT);
        assert!(warning.unwrap().contains("is empty"));
        // A folder cannot be read as text.
        assert!(read_fork_prompt(Some(&dir)).1.is_some());
        assert_eq!(
            read_fork_prompt(None),
            (BUNDLED_FORK_PROMPT.to_string(), None)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_fork_resume_prompt_has_its_own_key_file_and_fallback() {
        assert_eq!(
            Config::default().fork_resume_prompt,
            PathBuf::from("prompts/fork-resume.md")
        );
        let cfg = Config::parse(r#"{"fork_resume_prompt":"/tmp/r.md"}"#).unwrap();
        assert_eq!(cfg.fork_resume_prompt, PathBuf::from("/tmp/r.md"));
        for bad in [
            r#"{"fork_resume_prompt":""}"#,
            r#"{"fork_resume_prompt":3}"#,
        ] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
        let dir = temp_dir();
        ensure_default_prompts(&dir);
        let file = dir.join(DEFAULT_FORK_RESUME_PROMPT_FILE);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            BUNDLED_FORK_RESUME_PROMPT
        );
        std::fs::write(&file, "mine").unwrap();
        ensure_default_prompts(&dir);
        assert_eq!(
            read_fork_resume_prompt(Some(&file)),
            ("mine".to_string(), None)
        );
        let (text, warning) = read_fork_resume_prompt(Some(&dir.join("none.md")));
        assert_eq!(text, BUNDLED_FORK_RESUME_PROMPT);
        assert!(warning.unwrap().starts_with("Fork resume prompt"));
        assert!(BUNDLED_FORK_RESUME_PROMPT.starts_with("The attached file is the state"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_bundled_fork_prompt_is_the_shipped_asset() {
        assert!(BUNDLED_FORK_PROMPT.starts_with("Generate a dense, machine-efficient"));
        assert!(BUNDLED_FORK_PROMPT.contains("## NEXT ACTION"));
    }

    #[test]
    fn rich_output_prompt_defaults_on_takes_a_path_and_can_be_turned_off() {
        let file = |text| Config::parse(text).unwrap().rich_output_prompt;
        assert_eq!(file("{}"), Some(PathBuf::from("prompts/rich-output.md")));
        assert_eq!(
            file(r#"{"rich_output_prompt":" /tmp/r.md "}"#),
            Some(PathBuf::from("/tmp/r.md"))
        );
        assert_eq!(file(r#"{"rich_output_prompt":null}"#), None);
        assert_eq!(file(r#"{"rich_output_prompt":""}"#), None);
        assert!(Config::parse(r#"{"rich_output_prompt":3}"#).is_err());

        let dir = temp_dir();
        ensure_default_prompts(&dir);
        let seeded = dir.join(DEFAULT_RICH_OUTPUT_PROMPT_FILE);
        let bundled = Some(BUNDLED_RICH_OUTPUT_PROMPT.trim().to_string());
        assert_eq!(read_rich_output_prompt(&seeded), (bundled.clone(), None));
        std::fs::write(&seeded, " \n").unwrap();
        assert_eq!(read_rich_output_prompt(&seeded), (None, None));
        let (text, warning) = read_rich_output_prompt(&dir.join("none.md"));
        assert_eq!(text, bundled);
        assert!(warning.unwrap().starts_with("Rich output prompt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shortcuts_default_and_override() {
        let km = |text| Config::parse(text).unwrap().shortcuts;
        assert_eq!(km("{}"), Arc::new(Keymap::default()));
        let custom = km(r#"{"shortcuts":{"new_session":"cmd+shift+j"}}"#);
        let binding = custom.find(keymap::Action::NewSession).unwrap();
        assert_eq!(binding.keys.len(), 1);
        assert_eq!(
            binding.keys[0].mods,
            egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT)
        );
        assert_eq!(binding.keys[0].key, egui::Key::J);
    }

    #[test]
    fn font_size_is_clamped() {
        assert_eq!(Config::parse(r#"{"font_size":2}"#).unwrap().font_size, 9.0);
        assert_eq!(
            Config::parse(r#"{"font_size":99}"#).unwrap().font_size,
            28.0
        );
    }

    #[test]
    fn invalid_content_is_an_error() {
        for bad in [
            "",
            "{",
            "[]",
            r#"{"font_size":"big"}"#,
            r#"{"font_family":3}"#,
            r#"{"font_family":" "}"#,
            r#"{"shortcuts":[]}"#,
            r#"{"shortcuts":{"new_session":"cmd+"}}"#,
            r#"{"shortcuts":{"no_such_action":"cmd+j"}}"#,
            r#"{"shortcuts":{"new_session":"cmd+n"}}"#,
        ] {
            assert!(Config::parse(bad).is_err(), "{bad:?}");
        }
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xade-config-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn load_creates_defaults_and_reports_bad_files() {
        let dir = temp_dir();
        let file = path(&dir);
        let (cfg, err) = load(&file);
        assert_eq!((cfg, err), (Config::default(), None));
        let written = std::fs::read_to_string(&file).unwrap();
        assert_eq!(Config::parse(&written).unwrap(), Config::default());
        assert!(written.contains('\n') && written.contains("\"font_family\": \"Inter\""));
        assert!(written.contains("\"new_session\": \"cmd+t\""));

        std::fs::write(&file, "{ nope").unwrap();
        let (cfg, err) = load(&file);
        assert_eq!(cfg, Config::default());
        assert!(err.unwrap().starts_with("settings.json: invalid JSON"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_json_migrates_unless_settings_json_exists() {
        let dir = temp_dir();
        std::fs::write(dir.join("config.json"), "{\"font_size\":15}").unwrap();
        let file = path(&dir);
        assert!(file.ends_with("settings.json") && !dir.join("config.json").exists());
        assert_eq!(load(&file).0.font_size, 15.0);
        std::fs::write(dir.join("config.json"), "{\"font_size\":20}").unwrap();
        path(&dir);
        assert!(dir.join("config.json").exists());
        assert_eq!(load(&file).0.font_size, 15.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watch_starts_one_check_per_interval_and_records_what_landed() {
        let dir = temp_dir();
        let file = path(&dir);
        std::fs::write(&file, "{}").unwrap();
        let mut w = Watch::new(file.clone());
        let t0 = w.checked;
        let tick = |n: u64| t0 + POLL * n as u32;
        assert!(!w.due(t0 + Duration::from_millis(500)), "too soon");
        assert!(w.due(tick(1)));
        assert!(!w.due(tick(2)), "one in flight");
        assert_eq!(w.known(), mtime(&file));
        w.landed(None);
        assert_eq!(w.known(), None);
        assert!(!w.due(tick(2) - Duration::from_millis(1)), "too soon");
        assert!(w.due(tick(3)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_default_fonts_ship_with_the_app() {
        use egui::FontFamily::{Monospace, Proportional};
        let (defs, error) = font_definitions(Some("inter"), "jetbrains mono");
        assert_eq!(error, None);
        assert_eq!(defs.families[&Proportional][0], BUNDLED_FONT);
        assert_eq!(defs.families[&Monospace][0], MONO_FONT);
        assert_eq!(defs.families[&semibold_family()][0], SEMIBOLD_FONT);
        assert_eq!(defs.families[&chat_family()][0], CHAT_FONT);
        // Either bundled family serves either use; the mono one has no other weight.
        let (defs, error) = font_definitions(Some("jetbrains mono"), "Inter");
        assert_eq!(error, None);
        for family in [Proportional, semibold_family(), chat_family()] {
            assert_eq!(defs.families[&family][0], MONO_FONT);
        }
        assert_eq!(defs.families[&Monospace][0], BUNDLED_FONT);
    }

    #[test]
    fn unknown_fonts_are_reported_and_leave_the_icons_and_families() {
        let missing = "No Such Family \u{1F680}";
        let (defs, error) = font_definitions(Some(missing), missing);
        let error = error.unwrap();
        assert!(error.contains("font_family: ") && error.contains("code_font_family: "));
        assert!(error.contains("not installed"));
        assert_eq!(
            defs.families,
            font_definitions(None, MONO_FONT).0.families,
            "egui's UI font, and the bundled code font"
        );
        assert!(defs.families[&egui::FontFamily::Proportional].contains(&ICON_FONT.to_string()));
    }

    #[test]
    fn the_code_font_has_its_own_key() {
        let cfg = Config::parse(r#"{"code_font_family":"Menlo"}"#).unwrap();
        assert_eq!(cfg.code_font_family, "Menlo");
        assert_eq!(cfg.font_family, Config::default().font_family);
        let null = Config::parse(r#"{"code_font_family":null}"#).unwrap();
        assert_eq!(null, Config::default());
        for bad in [r#"{"code_font_family":3}"#, r#"{"code_font_family":" "}"#] {
            assert!(Config::parse(bad).unwrap_err().contains("code_font_family"));
        }
    }

    #[test]
    fn only_chat_text_gets_the_taller_row() {
        let ctx = egui::Context::default();
        ctx.set_fonts(font_definitions(Some(BUNDLED_FONT), MONO_FONT).0);
        ctx.run_pass(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        let row = |family| ctx.fonts_mut(|f| f.row_height(&egui::FontId::new(20.0, family)));
        let plain = row(egui::FontFamily::Proportional);
        let chat = row(chat_family());
        assert!(
            (chat - 20.0 * CHAT_ROW_EM).abs() <= 1.0 && chat > plain + 2.0,
            "chat {chat}, plain {plain}"
        );
        assert_eq!(with_row_height(b"not a font", CHAT_ROW_EM), None);
    }

    #[test]
    fn theme_mode_picks_the_preset_and_each_has_its_own_block() {
        let cfg = Config::parse("{}").unwrap();
        assert_eq!(cfg.theme_mode, Mode::Dark);
        assert_eq!(cfg.palette(), &Palette::preset(Mode::Dark));
        // A dark override from before the light preset existed does not leak into light.
        let cfg = Config::parse(
            r##"{"theme_mode": "light", "theme": {"text": "#000001"},
                "theme_light": {"bg_app": "#000002"}}"##,
        )
        .unwrap();
        assert_eq!(cfg.palette().text, Palette::preset(Mode::Light).text);
        assert_eq!(cfg.palette().bg_app, egui::Color32::from_rgb(0, 0, 2));
        assert!(Config::parse(r#"{"theme_mode": "blue"}"#)
            .unwrap_err()
            .contains("theme_mode"));
    }

    #[test]
    fn saving_the_theme_mode_changes_only_that_value() {
        let set = |text: &str| with_string_key(text, "theme_mode", "light").unwrap();
        // Replaced in place; a nested key or a string value of the same name is left alone.
        assert_eq!(
            set("{\n  \"a\": {\"theme_mode\": 1},\n  \"theme_mode\" :  \"dark\",\n  \"b\": \"theme_mode\"\n}\n"),
            "{\n  \"a\": {\"theme_mode\": 1},\n  \"theme_mode\" :  \"light\",\n  \"b\": \"theme_mode\"\n}\n"
        );
        // Added to a file from before the key existed.
        assert_eq!(
            set("{\n  \"font_size\": 14\n}"),
            "{\n  \"theme_mode\": \"light\",\n  \"font_size\": 14\n}"
        );
        assert_eq!(set("{}"), "{\n  \"theme_mode\": \"light\"\n}");
        // Every repeat is replaced, whichever the parser would keep.
        assert_eq!(
            set(r#"{"theme_mode":"dark","theme_mode":"dark"}"#),
            r#"{"theme_mode":"light","theme_mode":"light"}"#
        );
        for bad in ["{", "[]", ""] {
            assert!(
                with_string_key(bad, "theme_mode", "light").is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn restore_defaults_backs_up_the_old_file_and_parses_back_to_defaults() {
        let dir = std::env::temp_dir().join(format!("xade-cfg-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        std::fs::write(&file, r#"{"font_size": 20}"#).unwrap();
        restore_defaults(&file).unwrap();
        let bak = std::fs::read_to_string(dir.join("settings.json.bak")).unwrap();
        assert!(bak.contains("20"));
        let cfg = Config::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(cfg, Config::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
