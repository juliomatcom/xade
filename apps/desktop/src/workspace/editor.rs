//! Editor windows: one text file per window, tiled in the workspace grid beside the sessions.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant, SystemTime};

use egui::{RichText, TextStyle};
use egui_commonmark::CommonMarkCache;
use egui_extras::syntax_highlighting::SyntectSettings;

mod highlight;
use highlight::{syntax_token, HighlightKey, TextGalley};
pub use highlight::{HighlightJob, Highlighted, Loaded};

use crate::chat::rich::markdown::preview_virtual;
use crate::chat::rich::tool_card::language_from_path;
use crate::settings::keymap::{self, Action};
use crate::settings::theme;
use crate::widgets::scroll_list::VirtualHeights;
use crate::windows::header;
use crate::windows::session::ViewOut;

/// Larger text files are refused.
pub const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;
/// Larger image files are refused.
pub const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
/// How often open files are compared with their mtime on disk.
pub const DISK_POLL: Duration = Duration::from_secs(2);
const IMAGE_EXTS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"];

/// Whether `path` has a raster image extension supported by the file window.
pub fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTS.iter().any(|ext| ext.eq_ignore_ascii_case(e)))
}

/// Content read off the UI thread when opening a file.
pub enum FileContent {
    Text(String),
    Image(egui::ColorImage),
}

/// Picture state when a file window displays an image instead of text.
pub struct ImageState {
    /// Decoded pixels waiting for GPU upload on the next frame; cleared right after upload.
    pending: Option<egui::ColorImage>,
    texture: Option<egui::TextureHandle>,
    /// Pixel dimensions `[width, height]`.
    pub size: [usize; 2],
    /// `false` fits to the window; `true` shows 1:1 pixels inside a scroll area.
    pub actual_size: bool,
    /// A disk check that may decode this image is in flight.
    pub reloading: bool,
}

impl ImageState {
    fn new(pixels: egui::ColorImage) -> Self {
        let size = pixels.size;
        ImageState {
            pending: Some(pixels),
            texture: None,
            size,
            actual_size: false,
            reloading: false,
        }
    }
}

/// The theme egui picks on a light background; replaced with Xade's, which reads better there.
const EGUI_LIGHT_THEME: &str = "Solarized (light)";

/// bat's syntax set (two-face): far more languages than syntect's defaults. One static, since
/// egui memoizes highlighting by the settings' address.
pub static SYNTAX: LazyLock<SyntectSettings> = LazyLock::new(|| {
    let mut settings = SyntectSettings {
        ps: two_face::syntax::extra_newlines(),
        ts: two_face::re_exports::syntect::highlighting::ThemeSet::load_defaults(),
    };
    if let Some(theme) =
        crate::chat::rich::markdown::load_code_theme(crate::settings::theme::Mode::Light)
    {
        settings.ts.themes.insert(EGUI_LIGHT_THEME.into(), theme);
    }
    settings
});

/// Loads `SYNTAX` on a background worker once per process so the first opened editor or diff
/// modal never stalls a frame.
pub fn warm_syntax(rt: &tokio::runtime::Handle) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        rt.spawn_blocking(|| {
            LazyLock::force(&SYNTAX);
        });
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct EditorId(pub u32);

pub struct EditorVm {
    pub id: EditorId,
    pub path: Option<PathBuf>,
    /// The N of "Untitled-N.md" while there is no path.
    pub untitled: u32,
    pub text: String,
    pub dirty: bool,
    /// Bumped on every edit; a save clears `dirty` only if it saw the latest one.
    pub revision: u64,
    /// A save is in flight.
    pub busy: bool,
    pub close_after_save: bool,
    pub preview: bool,
    /// The file is still being read: nothing to show, edit or save yet.
    pub loading: bool,
    /// The frame a switch between preview and source was asked in, until it is made.
    switching: Option<u64>,
    pub disk_mtime: Option<SystemTime>,
    /// The file changed on disk while this editor had unsaved edits.
    pub disk_changed: bool,
    pub collapsed: bool,
    pub window_rect: Option<egui::Rect>,
    pub apply_rect: Option<egui::Rect>,
    /// 1-based inclusive lines of the last non-empty selection; kept while focus is elsewhere.
    pub selection: Option<(usize, usize)>,
    /// Present when this window displays an image rather than text.
    pub image: Option<ImageState>,
    /// The line numbers, rebuilt only when the line count changes.
    gutter: Gutter,
    /// Cached syntax-highlighted text galley, reused in O(1) when unchanged.
    text_galley: TextGalley,
    /// The text edit's cursor last frame, so the selection is worked out only when it moves.
    last_cursor: Option<egui::text::CCursorRange>,
    /// Heights of top-level blocks in Markdown Preview, so only visible blocks are drawn.
    preview_heights: VirtualHeights,
}

/// Line numbers of a text, and their laid-out galley.
/// egui drops every layout when it rebuilds the font atlas (a theme switch, other fonts, a full
/// atlas), and a galley kept across that draws the wrong glyphs. egui hands back this same
/// one-letter galley exactly as long as the atlas lasts, so a kept galley is stored with it.
/// The app asks for it in every frame, so it also outlasts frames that draw no editor.
pub(crate) fn atlas_stamp(ui: &egui::Ui) -> Arc<egui::Galley> {
    let font = egui::FontId::monospace(10.0);
    ui.fonts_mut(|f| f.layout_no_wrap("x".to_owned(), font, egui::Color32::WHITE))
}

#[derive(Default)]
struct Gutter {
    /// `(revision, text length)` the line count was taken at.
    key: Option<(u64, usize)>,
    lines: usize,
    numbers: String,
    galley_key: Option<(usize, u32, egui::Color32, u32)>,
    galley: Option<Arc<egui::Galley>>,
    /// The `atlas_stamp` `galley` was laid out under.
    atlas: Option<Arc<egui::Galley>>,
    /// With word wrap: the text galley the numbers follow, their color, and their galley.
    wrapped: Option<(Arc<egui::Galley>, egui::Color32, Arc<egui::Galley>)>,
}

impl Gutter {
    /// Counts the lines in `text` at `revision` (only after an edit or reload) and returns the
    /// width of the widest line number.
    fn line_count(&mut self, text: &str, revision: u64) -> usize {
        let key = (revision, text.len());
        if self.key != Some(key) {
            self.key = Some(key);
            let lines = text.split('\n').count();
            if lines != self.lines {
                self.lines = lines;
                self.numbers.clear();
            }
        }
        self.lines
    }

    /// The numbers for `text` at `revision`: the lines are counted only after an edit (or a
    /// reload, which changes the length), and the numbers rebuilt only when that count changed.
    fn numbers(&mut self, text: &str, revision: u64) -> &str {
        let lines = self.line_count(text, revision);
        if self.numbers.is_empty() {
            let digits = lines.to_string().len().max(2);
            self.numbers = (1..=lines)
                .map(|n| format!("{n:>digits$}"))
                .collect::<Vec<_>>()
                .join("\n");
        }
        &self.numbers
    }

    /// Width of the widest line number in `font`, without laying out the full gutter.
    fn width(&mut self, ui: &egui::Ui, text: &str, revision: u64, font: &egui::FontId) -> f32 {
        let digits = self.line_count(text, revision).to_string().len().max(2);
        let sample = "8".repeat(digits);
        ui.fonts_mut(|f| {
            f.layout_no_wrap(sample, font.clone(), egui::Color32::TRANSPARENT)
                .size()
                .x
        })
    }

    /// The numbers beside a wrapped text: each on the first row of its line, in step with
    /// `rows`. Rebuilt only when that galley is laid out again.
    fn wrapped_galley(
        &mut self,
        ui: &egui::Ui,
        rows: &Arc<egui::Galley>,
        font: egui::FontId,
        color: egui::Color32,
    ) -> Arc<egui::Galley> {
        if let Some((of, in_color, galley)) = &self.wrapped {
            if Arc::ptr_eq(of, rows) && *in_color == color {
                return Arc::clone(galley);
            }
        }
        let lines = rows.rows.iter().filter(|r| r.ends_with_newline).count()
            + usize::from(!rows.rows.is_empty());
        let digits = lines.to_string().len().max(2);
        let mut numbers = String::new();
        let (mut line, mut starts) = (0, true);
        for (i, row) in rows.rows.iter().enumerate() {
            if i > 0 {
                numbers.push('\n');
            }
            if starts {
                line += 1;
                numbers.push_str(&format!("{line:>digits$}"));
            }
            starts = row.ends_with_newline;
        }
        let job = egui::text::LayoutJob::simple(numbers, font, color, f32::INFINITY);
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        self.wrapped = Some((Arc::clone(rows), color, Arc::clone(&galley)));
        galley
    }

    fn galley(
        &mut self,
        ui: &egui::Ui,
        text: &str,
        revision: u64,
        font: egui::FontId,
        color: egui::Color32,
    ) -> Arc<egui::Galley> {
        self.numbers(text, revision);
        let gkey = (
            self.lines,
            font.size.to_bits(),
            color,
            ui.ctx().pixels_per_point().to_bits(),
        );
        let atlas = atlas_stamp(ui);
        let same_atlas = self.atlas.as_ref().is_some_and(|a| Arc::ptr_eq(a, &atlas));
        if same_atlas && self.galley_key == Some(gkey) {
            if let Some(g) = &self.galley {
                return Arc::clone(g);
            }
        }
        let job = egui::text::LayoutJob::simple(self.numbers.clone(), font, color, f32::INFINITY);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        self.galley_key = Some(gkey);
        self.galley = Some(Arc::clone(&g));
        self.atlas = Some(atlas);
        g
    }
}

impl EditorVm {
    pub fn title(&self) -> String {
        match &self.path {
            Some(p) => p
                .file_name()
                .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into()),
            None => format!("Untitled-{}.md", self.untitled),
        }
    }

    fn language(&self) -> &'static str {
        self.path
            .as_deref()
            .map_or("md", |p| language_from_path(&p.to_string_lossy()))
    }

    fn is_markdown(&self) -> bool {
        self.language() == "md"
    }

    /// Fills a loading editor with what was read.
    pub fn finish_loading(&mut self, loaded: Loaded) {
        self.loading = false;
        self.disk_mtime = loaded.mtime;
        self.revision += 1;
        match loaded.content {
            FileContent::Text(text) => self.text = text,
            FileContent::Image(pixels) => self.set_image(pixels),
        }
        if let Some(mut highlighted) = loaded.highlighted {
            highlighted.set_revision(self.revision);
            self.text_galley.replace(highlighted);
        }
    }

    /// Takes the highlighting a `HighlightJob` of this editor computed.
    pub fn highlighted(&mut self, done: Highlighted) {
        self.text_galley.receive(done);
    }

    /// Whether the source can be drawn in this frame. A large text that must be highlighted from
    /// scratch (first draw without `Loaded`, another theme or font size, another language) first
    /// waits for `job`, set here once.
    fn highlight_ready(&mut self, style: &egui::Style, job: &mut Option<HighlightJob>) -> bool {
        let language = syntax_token(self.path.as_deref());
        self.text_galley
            .ensure_ready(self.id, &self.text, self.revision, language, style, job)
    }

    /// Schedules an off-thread continuation if an incremental edit left tail lines unpropagated.
    fn poll_highlight_continuation(&mut self, style: &egui::Style, job: &mut Option<HighlightJob>) {
        self.text_galley.poll_continuation(self.id, style, job);
    }

    /// Replaces the text with the file's current content.
    pub fn reload(&mut self) -> Result<(), String> {
        let path = self.path.clone().ok_or("no file to reload")?;
        self.apply_disk_text(read_file(&path)?, mtime(&path));
        Ok(())
    }

    /// Takes `text` read from disk as the content; `mtime` is the file's modified time.
    pub fn apply_disk_text(&mut self, text: String, mtime: Option<SystemTime>) {
        self.text = text;
        self.dirty = false;
        self.revision += 1;
        self.disk_changed = false;
        self.disk_mtime = mtime;
    }

    pub fn is_image(&self) -> bool {
        self.image.is_some()
    }

    /// Replaces the displayed image after an off-thread reload, keeping the zoom choice. The
    /// caller records the file's mtime.
    pub fn set_image(&mut self, pixels: egui::ColorImage) {
        let size = pixels.size;
        if let Some(img) = self.image.as_mut() {
            img.size = size;
            img.pending = Some(pixels);
            img.reloading = false;
        } else {
            self.image = Some(ImageState::new(pixels));
        }
        self.revision += 1;
        self.disk_changed = false;
    }
}

/// One editor's file to compare with disk, copied off the UI thread.
pub struct DiskJob {
    pub id: EditorId,
    pub path: PathBuf,
    /// The mtime the editor last saw.
    pub known: Option<SystemTime>,
    pub image: bool,
    pub dirty: bool,
}

/// What a changed file turned into: text or pixels read, or just a flag for a dirty editor.
pub enum DiskChange {
    Text {
        text: Result<String, String>,
    },
    Image {
        pixels: Result<egui::ColorImage, String>,
    },
    ChangedWhileDirty,
}

/// Compares one file with its editor (blocking): `None` when the mtime is unchanged or unreadable,
/// else the new mtime and what to do. Dirty text is not read, only flagged.
pub fn check_disk(job: DiskJob) -> Option<(EditorId, SystemTime, DiskChange)> {
    let now = mtime(&job.path)?;
    if Some(now) == job.known {
        return None;
    }
    let change = if job.image {
        DiskChange::Image {
            pixels: read_image(&job.path),
        }
    } else if job.dirty {
        DiskChange::ChangedWhileDirty
    } else {
        DiskChange::Text {
            text: read_file(&job.path),
        }
    };
    Some((job.id, now, change))
}

/// All editors plus the state around them.
#[derive(Default)]
pub struct Editors {
    pub map: HashMap<EditorId, EditorVm>,
    next_id: u32,
    next_untitled: u32,
    /// The editor the "Save changes?" modal is about.
    pub pending_close: Option<EditorId>,
    pub checked: Option<Instant>,
    /// A disk check is running off the UI thread.
    pub checking: bool,
    /// The editor window focused most recently; sessions are told about its file.
    pub last_focused: Option<EditorId>,
}

impl Editors {
    /// A window for `path` shown while the file is read; `finish_loading` fills it.
    pub fn create_loading(&mut self, path: PathBuf) -> EditorId {
        let id = self.create(Some(path), String::new());
        if let Some(vm) = self.map.get_mut(&id) {
            vm.loading = true;
        }
        id
    }

    /// The window still waiting for `path` to be read.
    pub fn find_loading(&self, path: &Path) -> Option<EditorId> {
        self.find_path(path)
            .filter(|id| self.map.get(id).is_some_and(|vm| vm.loading))
    }

    pub fn create(&mut self, path: Option<PathBuf>, text: String) -> EditorId {
        self.next_id += 1;
        let id = EditorId(self.next_id);
        let untitled = if path.is_none() {
            self.next_untitled += 1;
            self.next_untitled
        } else {
            0
        };
        let disk_mtime = path.as_deref().and_then(mtime);
        self.map.insert(
            id,
            EditorVm {
                id,
                path,
                untitled,
                text,
                dirty: false,
                revision: 0,
                busy: false,
                close_after_save: false,
                preview: false,
                loading: false,
                switching: None,
                disk_mtime,
                disk_changed: false,
                collapsed: false,
                window_rect: None,
                apply_rect: None,
                selection: None,
                image: None,
                gutter: Gutter::default(),
                text_galley: TextGalley::default(),
                last_cursor: None,
                preview_heights: VirtualHeights::default(),
            },
        );
        id
    }

    pub fn create_image(&mut self, path: PathBuf, pixels: egui::ColorImage) -> EditorId {
        self.next_id += 1;
        let id = EditorId(self.next_id);
        let disk_mtime = mtime(&path);
        self.map.insert(
            id,
            EditorVm {
                id,
                path: Some(path),
                untitled: 0,
                text: String::new(),
                dirty: false,
                revision: 0,
                busy: false,
                close_after_save: false,
                preview: false,
                loading: false,
                switching: None,
                disk_mtime,
                disk_changed: false,
                collapsed: false,
                window_rect: None,
                apply_rect: None,
                selection: None,
                image: Some(ImageState::new(pixels)),
                gutter: Gutter::default(),
                text_galley: TextGalley::default(),
                last_cursor: None,
                preview_heights: VirtualHeights::default(),
            },
        );
        id
    }

    /// The context tag for the most recently focused editor that has a file; `None` when that
    /// editor was closed or never saved.
    pub fn ide_context(&self) -> Option<String> {
        let vm = self.map.get(&self.last_focused?)?;
        Some(ide_context(vm.path.as_deref()?, vm.selection))
    }

    pub fn find_path(&self, path: &Path) -> Option<EditorId> {
        self.map
            .values()
            .find(|e| e.path.as_deref() == Some(path))
            .map(|e| e.id)
    }
}

pub enum SaveOutcome {
    Saved(PathBuf),
    /// The save dialog was dismissed.
    Cancelled,
    Failed(String),
}

pub fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Reads a UTF-8 text file of at most `MAX_FILE_BYTES`.
pub fn read_file(path: &Path) -> Result<String, String> {
    let name = display_name(path);
    let meta = std::fs::metadata(path).map_err(|e| format!("Cannot open {name}: {e}"))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{name} is larger than 5 MB"));
    }
    std::fs::read_to_string(path).map_err(|e| format!("Cannot open {name}: {e}"))
}

/// Decodes a raster image of at most `MAX_IMAGE_BYTES` into RGBA pixels (blocking).
pub fn read_image(path: &Path) -> Result<egui::ColorImage, String> {
    let name = display_name(path);
    let meta = std::fs::metadata(path).map_err(|e| format!("Cannot open {name}: {e}"))?;
    if meta.len() > MAX_IMAGE_BYTES {
        let mb = MAX_IMAGE_BYTES / (1024 * 1024);
        return Err(format!("{name} is larger than {mb} MB"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot open {name}: {e}"))?;
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Cannot open {name}: {e}"))?;
    let rgba = reader
        .decode()
        .map_err(|e| format!("Cannot open {name}: {e}"))?
        .into_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [w as usize, h as usize],
        rgba.as_raw(),
    ))
}

/// Reads `path` as an image when its extension is a supported raster format, else as UTF-8 text.
pub fn read_entry(path: &Path) -> Result<FileContent, String> {
    if is_image_path(path) {
        read_image(path).map(FileContent::Image)
    } else {
        read_file(path).map(FileContent::Text)
    }
}

fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Writes through a temp file in the same directory, then renames it over `path`.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path.file_name().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no file name")
    })?;
    let tmp = dir.join(format!(
        ".{}.xade-{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        if let Ok(meta) = std::fs::metadata(path) {
            if let Err(e) = std::fs::set_permissions(&tmp, meta.permissions()) {
                tracing::warn!(error = %e, "could not keep the file's permissions");
            }
        }
        std::fs::rename(&tmp, path)
    };
    let res = write();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// How file windows draw their text, from settings.
#[derive(Clone, Copy, Debug, Default)]
pub struct TextOptions {
    /// Mark every space and tab.
    pub show_whitespace: bool,
    /// Break long lines at the window's edge instead of scrolling sideways.
    pub word_wrap: bool,
}

pub struct EditorOut {
    pub view: ViewOut,
    pub error: Option<String>,
    /// To run off the UI thread and give back with `EditorVm::highlighted`.
    pub highlight: Option<HighlightJob>,
}

/// 1-based inclusive lines covered by the char range, `None` when it selects nothing. A range that
/// ends at the very start of a line does not count that line.
pub fn selected_lines(text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    if start >= end {
        return None;
    }
    let line_of = |index: usize| 1 + text.chars().take(index).filter(|c| *c == '\n').count();
    let first = line_of(start);
    let last = line_of(end - 1).max(first);
    Some((first, last))
}

/// The tag the VS Code extension puts before a prompt so the model knows what the user is looking
/// at; it saves the discovery turns (Glob, Grep) a bare prompt would start with.
pub fn ide_context(path: &Path, selection: Option<(usize, usize)>) -> String {
    let path = path.display();
    let selected = match selection {
        Some((a, b)) if a == b => format!(" Line {a} is selected."),
        Some((a, b)) => format!(" Lines {a} to {b} are selected."),
        None => String::new(),
    };
    format!(
        "<ide_opened_file>The user opened the file {path} in the IDE.{selected} \
This may or may not be related to the current task.</ide_opened_file>"
    )
}

/// One editor window: its content, then the overlay of a view switch.
pub fn show(
    ui: &mut egui::Ui,
    vm: &mut EditorVm,
    md_cache: &mut CommonMarkCache,
    maximized: bool,
    focused: bool,
    options: TextOptions,
) -> EditorOut {
    let area = ui.max_rect();
    let out = content(ui, vm, md_cache, maximized, focused, options);
    switch_view(ui, vm, area);
    out
}

/// Swaps preview and source behind a loading overlay over this window, once that is on screen:
/// the first frame of either can block on a large file.
fn switch_view(ui: &mut egui::Ui, vm: &mut EditorVm, area: egui::Rect) {
    let Some(asked) = vm.switching else {
        return;
    };
    let label = if vm.preview {
        "Loading file…"
    } else {
        "Loading preview…"
    };
    crate::widgets::loading::show_over(ui, area, label);
    if ui.ctx().cumulative_frame_nr() > asked && !ui.ctx().will_discard() {
        vm.preview = !vm.preview;
        vm.switching = None;
    }
    ui.ctx().request_repaint();
}

/// The header, the optional "changed on disk" bar, and the text.
fn content(
    ui: &mut egui::Ui,
    vm: &mut EditorVm,
    md_cache: &mut CommonMarkCache,
    maximized: bool,
    focused: bool,
    options: TextOptions,
) -> EditorOut {
    let mut out = EditorOut {
        view: ViewOut::default(),
        error: None,
        highlight: None,
    };
    let title = vm.title();
    let hover = vm
        .path
        .as_ref()
        .map_or_else(|| title.clone(), |p| p.display().to_string());
    let label = if vm.dirty {
        format!("{title} \u{25CF}")
    } else {
        title.clone()
    };
    let is_image = vm.is_image();
    let markdown_file = !is_image && vm.is_markdown();
    let path = vm.path.clone();
    let mut reveal_in_sidebar = None;
    let mut reveal_in_explorer = None;
    header::header_with_menu(
        ui,
        header::HeaderState {
            maximized,
            collapsed: vm.collapsed,
            focused,
        },
        "Close file",
        &mut out.view,
        &header::file_badge,
        |ui| {
            ui.add(egui::Label::new(RichText::new(label).strong()).truncate())
                .on_hover_text(hover);
            if let Some(img) = vm.image.as_mut() {
                ui.label(
                    RichText::new(format!("{} \u{00D7} {}", img.size[0], img.size[1]))
                        .small()
                        .color(theme::text_muted()),
                );
                if header::toggle(ui, img.actual_size, "1:1").clicked() {
                    img.actual_size = !img.actual_size;
                }
            } else if markdown_file
                && !vm.loading
                && header::toggle(ui, vm.preview, "Preview").clicked()
            {
                let frame = ui.ctx().cumulative_frame_nr();
                vm.switching.get_or_insert(frame);
            }
        },
        |ui| {
            let reveal_btn = egui::Button::new("Reveal in sidebar")
                .shortcut_text(keymap::shortcut_text(Action::RevealInSidebar));
            if ui
                .add_enabled(path.is_some(), reveal_btn)
                .on_disabled_hover_text("Save this file first")
                .clicked()
            {
                reveal_in_sidebar = path.clone();
                ui.close();
            }
            if let Some(p) = &path {
                if ui.button("View in explorer").clicked() {
                    reveal_in_explorer = Some(p.parent().unwrap_or(p).to_path_buf());
                    ui.close();
                }
                if ui.button("Copy full path").clicked() {
                    ui.ctx().copy_text(p.display().to_string());
                    ui.close();
                }
            }
            ui.separator();
        },
    );
    out.view.reveal_in_sidebar = reveal_in_sidebar;
    out.view.reveal_in_explorer = reveal_in_explorer;
    if vm.collapsed {
        return out;
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.inner_margin(egui::Margin::same(6)))
        .show(ui, |ui| {
            if vm.loading {
                let area = ui.max_rect();
                crate::widgets::loading::show_over(ui, area, "Loading file…");
            } else if is_image {
                show_image(ui, vm, &title);
            } else {
                if vm.disk_changed {
                    out.error = disk_bar(ui, vm);
                }
                if vm.preview && markdown_file {
                    let id = crate::workspace::find::preview_id(vm.id);
                    let mark = crate::workspace::find::mark(
                        ui.ctx(),
                        crate::workspace::WindowKind::Editor(vm.id),
                    );
                    let jump = mark
                        .as_ref()
                        .is_some_and(|m| crate::workspace::find::take_jump(ui, m));
                    let out = egui::ScrollArea::vertical()
                        .id_salt(("preview", vm.id))
                        .auto_shrink([false, false])
                        .show_viewport(ui, |ui, viewport| {
                            let origin_y = ui.cursor().min.y;
                            let from = ui
                                .ctx()
                                .graphics(|g| g.get(ui.layer_id()).map_or(0, |l| l.next_idx().0));
                            preview_virtual(
                                ui,
                                md_cache,
                                &mut vm.preview_heights,
                                origin_y,
                                viewport,
                                id,
                                &vm.text,
                                mark.as_ref(),
                                jump,
                            );
                            if mark.is_some() {
                                crate::workspace::find::blacken_current(ui, from);
                            }
                        });
                    vm.preview_heights.after(&out);
                } else if vm.highlight_ready(ui.style(), &mut out.highlight) {
                    edit(ui, vm, options);
                    vm.poll_highlight_continuation(ui.style(), &mut out.highlight);
                } else {
                    let area = ui.available_rect_before_wrap();
                    crate::widgets::loading::show_over(ui, area, "Loading file…");
                }
            }
        });
    out
}

/// Draws an image centered inside the window, scaled to fit or at 1:1 pixels inside a scroll area.
fn show_image(ui: &mut egui::Ui, vm: &mut EditorVm, title: &str) {
    let Some(img) = vm.image.as_mut() else {
        return;
    };
    if let Some(pixels) = img.pending.take() {
        let name = format!("file-image-{}", vm.id.0);
        img.texture = Some(
            ui.ctx()
                .load_texture(name, pixels, egui::TextureOptions::LINEAR),
        );
    }
    let Some(tex) = &img.texture else {
        return;
    };
    let natural = egui::vec2(img.size[0].max(1) as f32, img.size[1].max(1) as f32);
    let draw = |ui: &mut egui::Ui, size: egui::Vec2| {
        let resp = ui.add(
            egui::Image::from_texture((tex.id(), size))
                .fit_to_exact_size(size)
                .alt_text(title),
        );
        ui.painter().rect_stroke(
            resp.rect,
            0.0,
            egui::Stroke::new(1.0, theme::border()),
            egui::StrokeKind::Outside,
        );
    };
    if img.actual_size {
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let avail = ui.available_size();
                let pad_x = ((avail.x - natural.x) * 0.5).max(0.0);
                let pad_y = ((avail.y - natural.y) * 0.5).max(0.0);
                ui.add_space(pad_y);
                ui.horizontal(|ui| {
                    ui.add_space(pad_x);
                    draw(ui, natural);
                });
            });
    } else {
        let avail = (ui.available_size() - egui::vec2(4.0, 4.0)).max(egui::vec2(1.0, 1.0));
        let scale = (avail.x / natural.x).min(avail.y / natural.y).min(1.0);
        let size = (natural * scale).max(egui::vec2(1.0, 1.0));
        let pad = ((ui.available_size() - size) * 0.5).max(egui::Vec2::ZERO);
        ui.add_space(pad.y);
        ui.horizontal(|ui| {
            ui.add_space(pad.x);
            draw(ui, size);
        });
    }
}

fn disk_bar(ui: &mut egui::Ui, vm: &mut EditorVm) -> Option<String> {
    let mut err = None;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Changed on disk")
                .small()
                .color(theme::text_muted()),
        );
        if ui.small_button("Reload").clicked() {
            err = vm.reload().err();
        }
        if ui.small_button("Keep mine").clicked() {
            vm.disk_changed = false;
            vm.disk_mtime = vm.path.as_deref().and_then(mtime);
        }
    });
    err
}

/// The line-number gutter and the text edit, scrolling together.
fn edit(ui: &mut egui::Ui, vm: &mut EditorVm, options: TextOptions) {
    let font = TextStyle::Monospace.resolve(ui.style());
    let row_h = ui.fonts_mut(|f| f.row_height(&font));
    let avail = ui.available_size();
    let language = syntax_token(vm.path.as_deref());
    let EditorVm {
        id,
        text,
        dirty,
        revision,
        selection,
        gutter,
        text_galley,
        last_cursor,
        ..
    } = vm;
    let id = *id;
    let rev = *revision;
    let color = theme::text_muted();
    let wrap = options.word_wrap;
    let gutter_galley = (!wrap).then(|| gutter.galley(ui, text, rev, font.clone(), color));
    let gutter_width = if wrap {
        gutter.width(ui, text, rev, &font)
    } else {
        0.0
    };
    let edit_id = ui.make_persistent_id(("editor_text", id));
    let focused = ui.memory(|m| m.has_focus(edit_id));
    // Wrapped text never scrolls sideways.
    egui::ScrollArea::new([!wrap, true])
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                // Wrapped, the numbers depend on the rows, so they are painted once those exist.
                let numbers = if let Some(galley) = gutter_galley {
                    let label = egui::Label::new(egui::WidgetText::Galley(galley));
                    ui.add(label.selectable(false)).rect
                } else {
                    let size = egui::vec2(gutter_width, 0.0);
                    ui.allocate_exact_size(size, egui::Sense::hover()).0
                };
                let width =
                    (avail.x - numbers.width() - ui.spacing().item_spacing.x - 12.0).max(100.0);
                let rows = (avail.y / row_h).ceil() as usize;
                let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, width: f32| {
                    let buf = buf.as_str();
                    let key = HighlightKey::new(ui.style(), rev, buf.len(), language.clone());
                    let wrap_at = if wrap { width.floor() } else { f32::INFINITY };
                    text_galley.layout(ui, key, focused, buf, wrap_at)
                };
                let output = egui::TextEdit::multiline(text)
                    .id(edit_id)
                    .code_editor()
                    .frame(egui::Frame::NONE)
                    .desired_width(width)
                    .desired_rows(rows)
                    .layouter(&mut layouter)
                    .show(ui);
                if output.response.changed() {
                    *dirty = true;
                    *revision += 1;
                    text_galley.set_revision(*revision);
                }
                // The cached galley, not the output's: a selection copies that one every frame.
                if let Some(laid) = text_galley.galley.as_ref().filter(|_| wrap) {
                    let numbers_galley = gutter.wrapped_galley(ui, laid, font, color);
                    let pos = egui::pos2(numbers.left(), output.galley_pos.y);
                    ui.painter().galley(pos, numbers_galley, color);
                }
                if let Some(mark) =
                    crate::workspace::find::mark(ui.ctx(), crate::workspace::WindowKind::Editor(id))
                {
                    crate::workspace::find::paint_text_matches(
                        ui,
                        &output.galley,
                        output.galley_pos,
                        &mark,
                    );
                }
                if options.show_whitespace {
                    paint_whitespace(ui, &output.galley, output.galley_pos);
                }
                // Follows the cursor only while the text has focus: clicking into a session's
                // composer must not forget what was selected here.
                if output.response.has_focus() {
                    crate::widgets::selection_menu::mark_text_box(ui.ctx());
                    // Scanning the text for line numbers only when the cursor or text moved.
                    if output.cursor_range != *last_cursor || output.response.changed() {
                        *last_cursor = output.cursor_range;
                        *selection = output.cursor_range.and_then(|r| {
                            let range = r.as_sorted_char_range();
                            selected_lines(text, range.start.0, range.end.0)
                        });
                    }
                }
            });
        });
}

/// Indexes of the spaces and tabs of a row: all of them, like VS Code's `renderWhitespace: all`.
fn whitespace_in(row: &egui::epaint::text::Row) -> impl Iterator<Item = usize> + '_ {
    row.glyphs
        .iter()
        .enumerate()
        .filter(|(_, g)| g.chr == ' ' || g.chr == '\t')
        .map(|(i, _)| i)
}

/// Draws a faint dot over each space and a faint dash over each tab, only for what is on
/// screen.
fn paint_whitespace(ui: &egui::Ui, galley: &egui::Galley, pos: egui::Pos2) {
    let clip = ui.clip_rect();
    let color = theme::whitespace();
    let painter = ui.painter();
    for placed in &galley.rows {
        let rect = placed.rect();
        if pos.y + rect.bottom() < clip.top() {
            continue;
        }
        if pos.y + rect.top() > clip.bottom() {
            break;
        }
        let y = pos.y + rect.center().y;
        for i in whitespace_in(&placed.row) {
            let glyph = &placed.glyphs[i];
            let x = pos.x + placed.pos.x + glyph.pos.x;
            if x + glyph.advance_width < clip.left() {
                continue;
            }
            if x > clip.right() {
                break;
            }
            if glyph.chr == ' ' {
                // A square dot: two triangles, where a circle takes many.
                let center = egui::pos2(x + glyph.advance_width / 2.0, y);
                painter.rect_filled(
                    egui::Rect::from_center_size(center, egui::vec2(2.0, 2.0)),
                    0.0,
                    color,
                );
            } else {
                let (from, to) = (x + 2.0, x + glyph.advance_width - 2.0);
                painter.line_segment(
                    [egui::pos2(from, y), egui::pos2(to, y)],
                    egui::Stroke::new(1.0, color),
                );
            }
        }
    }
}

pub enum CloseChoice {
    Save,
    DontSave,
    Cancel,
}

/// "Save changes to <name>?"; Esc cancels.
pub fn close_modal(ctx: &egui::Context, name: &str) -> Option<CloseChoice> {
    let mut choice = None;
    let resp = crate::widgets::modal(ctx, egui::Id::unique("editor_close")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.label(theme::title(format!("Save changes to {name}?"), 16.0));
        ui.label(
            RichText::new("Your changes are lost if you don't save them.")
                .color(theme::text_muted()),
        );
        ui.add_space(6.0);
        crate::widgets::modal_actions(ui, |ui| {
            if ui.add(header::primary_button("Save")).clicked() {
                choice = Some(CloseChoice::Save);
            }
            if ui.button("Don't Save").clicked() {
                choice = Some(CloseChoice::DontSave);
            }
            if ui.button("Cancel").clicked() {
                choice = Some(CloseChoice::Cancel);
            }
        });
    });
    if choice.is_none() && resp.should_close() {
        choice = Some(CloseChoice::Cancel);
    }
    choice
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn selected_lines_are_one_based_and_skip_a_trailing_line_start() {
        let text = "one\ntwo\nthree\n";
        assert_eq!(selected_lines(text, 2, 2), None);
        assert_eq!(selected_lines(text, 0, 3), Some((1, 1)));
        assert_eq!(selected_lines(text, 2, 6), Some((1, 2)));
        assert_eq!(
            selected_lines(text, 0, 8),
            Some((1, 2)),
            "ends at the start of line 3"
        );
        assert_eq!(selected_lines(text, 4, 14), Some((2, 3)));
    }

    #[test]
    fn ide_context_names_the_file_and_the_selection() {
        let p = Path::new("/w/src/a.rs");
        let plain = ide_context(p, None);
        assert!(plain.starts_with("<ide_opened_file>"), "{plain}");
        assert!(
            plain.contains("/w/src/a.rs") && !plain.contains("selected"),
            "{plain}"
        );
        assert!(ide_context(p, Some((3, 3))).contains("Line 3 is selected"));
        assert!(ide_context(p, Some((3, 9))).contains("Lines 3 to 9 are selected"));
    }

    #[test]
    fn the_last_focused_editor_with_a_file_supplies_the_context() {
        let mut eds = Editors::default();
        assert_eq!(eds.ide_context(), None);
        let a = eds.create(Some(PathBuf::from("/w/a.rs")), String::new());
        let untitled = eds.create(None, String::new());
        eds.last_focused = Some(a);
        eds.map.get_mut(&a).unwrap().selection = Some((2, 4));
        let tag = eds.ide_context().unwrap();
        assert!(
            tag.contains("/w/a.rs") && tag.contains("Lines 2 to 4"),
            "{tag}"
        );
        eds.last_focused = Some(untitled);
        assert_eq!(eds.ide_context(), None, "no path to name");
        eds.map.remove(&a);
        eds.last_focused = Some(a);
        assert_eq!(eds.ide_context(), None, "closed");
    }

    fn frames(vm: &mut EditorVm, n: usize) {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut cache = CommonMarkCache::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        for _ in 0..n {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                show(ui, vm, &mut cache, false, false, MARKED);
            })
            .drop_without_applying_deltas();
        }
    }

    /// Whitespace marks on, no wrap.
    const MARKED: TextOptions = TextOptions {
        show_whitespace: true,
        word_wrap: false,
    };

    /// Draws `vm` in a window `width` wide and returns the right edge of every text drawn and
    /// the most rows any one text takes.
    fn drawn_text(vm: &mut EditorVm, width: f32, options: TextOptions) -> (f32, usize) {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut cache = CommonMarkCache::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 700.0));
        let mut found = (0.0_f32, 0);
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                show(ui, vm, &mut cache, false, false, options);
                found = ui.ctx().graphics(|g| {
                    let mut found = (0.0_f32, 0);
                    for c in g
                        .get(ui.layer_id())
                        .into_iter()
                        .flat_map(|l| l.all_entries())
                    {
                        if let egui::Shape::Text(t) = &c.shape {
                            found.0 = found.0.max(t.pos.x + t.galley.size().x);
                            found.1 = found.1.max(t.galley.rows.len());
                        }
                    }
                    found
                });
            })
            .drop_without_applying_deltas();
        }
        found
    }

    /// One long line between two short ones.
    fn with_a_long_line(ed: &mut Editors) -> EditorId {
        let long = "word ".repeat(100);
        ed.create(
            Some(PathBuf::from("/tmp/xade-nope/long.txt")),
            format!("first\n{long}\nlast"),
        )
    }

    #[test]
    fn long_lines_wrap_inside_the_window_unless_wrapping_is_off() {
        let mut ed = Editors::default();
        let id = with_a_long_line(&mut ed);
        let vm = ed.map.get_mut(&id).unwrap();
        let wrapped = TextOptions {
            word_wrap: true,
            ..MARKED
        };
        let (right, rows) = drawn_text(vm, 600.0, wrapped);
        assert!(right <= 600.0 && rows > 3, "{rows} rows up to x = {right}");
        // Rows break between words.
        let galley = vm.text_galley.galley.as_ref().unwrap();
        let ends_in_a_space =
            |row: &egui::epaint::text::PlacedRow| row.glyphs.last().is_some_and(|g| g.chr == ' ');
        assert!(ends_in_a_space(&galley.rows[1]), "a word was cut");
        let (right, rows) = drawn_text(vm, 600.0, MARKED);
        assert!(right > 600.0 && rows == 3, "{rows} rows up to x = {right}");
    }

    #[test]
    fn wrapped_line_numbers_sit_on_the_first_row_of_their_line() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut ed = Editors::default();
        let id = with_a_long_line(&mut ed);
        let vm = ed.map.get_mut(&id).unwrap();
        let mut cache = CommonMarkCache::default();
        let options = TextOptions {
            word_wrap: true,
            ..TextOptions::default()
        };
        let mut frame = |vm: &mut EditorVm, width: f32| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 700.0));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                show(ui, vm, &mut cache, false, false, options);
            })
            .drop_without_applying_deltas();
            let text = Arc::clone(vm.text_galley.galley.as_ref().unwrap());
            let numbers = Arc::clone(&vm.gutter.wrapped.as_ref().unwrap().2);
            (text, numbers)
        };
        let check = |text: &egui::Galley, numbers: &egui::Galley| {
            assert_eq!(numbers.rows.len(), text.rows.len());
            let lines: Vec<&str> = numbers.text().split('\n').collect();
            assert_eq!((lines[0], lines[1]), (" 1", " 2"));
            assert!(lines[2..lines.len() - 1].iter().all(|l| l.is_empty()));
            assert_eq!(lines.last(), Some(&" 3"));
            for (n, t) in numbers.rows.iter().zip(&text.rows) {
                assert!((n.pos.y - t.pos.y).abs() < 1.0, "out of step");
            }
        };
        frame(vm, 600.0);
        let (wide_text, wide_numbers) = frame(vm, 600.0);
        check(&wide_text, &wide_numbers);
        let (_, again) = frame(vm, 600.0);
        assert!(Arc::ptr_eq(&wide_numbers, &again), "rebuilt for nothing");
        // A narrower window wraps into more rows, and the numbers follow.
        let (text, numbers) = frame(vm, 320.0);
        assert!(text.rows.len() > wide_text.rows.len());
        check(&text, &numbers);
        // Word wrap never builds the full unwrapped gutter galley.
        assert!(vm.gutter.galley.is_none());
    }

    #[test]
    fn a_preview_table_wraps_inside_the_window() {
        let mut ed = Editors::default();
        let id = ed.create(
            Some(PathBuf::from("/tmp/xade-nope/notes.md")),
            crate::chat::rich::markdown::wide_table(),
        );
        let vm = ed.map.get_mut(&id).unwrap();
        vm.preview = true;
        let (right, rows) = drawn_text(vm, 500.0, MARKED);
        assert!(right <= 500.0, "text runs {right}px, past the window");
        assert!(rows > 3, "no sentence wrapped: {rows} rows at most");
    }

    #[test]
    fn every_space_and_tab_is_marked() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let text = "  a b  \n\tx\t\n\n  ";
        let marks = std::cell::RefCell::new(Vec::new());
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = TextStyle::Monospace.resolve(ui.style());
            let galley =
                ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, egui::Color32::WHITE));
            let mut found = Vec::new();
            for (r, placed) in galley.rows.iter().enumerate() {
                found.extend(whitespace_in(&placed.row).map(|g| (r, g)));
            }
            *marks.borrow_mut() = found;
        })
        .drop_without_applying_deltas();
        // Leading, inner and trailing ones, on text and whitespace-only lines alike.
        assert_eq!(
            marks.into_inner(),
            [
                (0, 0),
                (0, 1),
                (0, 3),
                (0, 5),
                (0, 6),
                (1, 0),
                (1, 2),
                (3, 0),
                (3, 1)
            ]
        );
    }

    fn long_text() -> String {
        (0..2000)
            .map(|i| format!("line {i}: fn main() {{ let x = {i}; }} // some text\n"))
            .collect()
    }

    #[test]
    fn line_numbers_are_rebuilt_only_when_the_line_count_changes() {
        let mut g = Gutter::default();
        assert_eq!(g.numbers("a\nb\nc", 0), " 1\n 2\n 3");
        let built = g.numbers("a\nb\nc", 0).as_ptr();
        assert_eq!(g.numbers("a\nb\nc", 0).as_ptr(), built, "same revision");
        assert_eq!(
            g.numbers("a\nb\nx", 1).as_ptr(),
            built,
            "edited, same lines"
        );
        assert_eq!(g.numbers("a\nb\nx\nd", 2), " 1\n 2\n 3\n 4");
        // A reload keeps the revision; its other length still recounts.
        assert_eq!(g.numbers("a", 2), " 1");
    }

    #[test]
    fn text_and_gutter_galleys_reuse_across_frames_and_update_on_edit() {
        let ctx = egui::Context::default();
        let mut ed = Editors::default();
        let id = ed.create(
            Some(PathBuf::from("/tmp/xade-nope/a.rs")),
            "fn main() {}\n".into(),
        );
        let vm = ed.map.get_mut(&id).unwrap();
        let mut cache = CommonMarkCache::default();
        let mut frame = |vm: &mut EditorVm| {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                show(ui, vm, &mut cache, false, false, TextOptions::default());
            })
            .drop_without_applying_deltas();
        };
        frame(vm);
        let first_text = Arc::clone(vm.text_galley.galley.as_ref().unwrap());
        let first_gutter = Arc::clone(vm.gutter.galley.as_ref().unwrap());
        frame(vm);
        assert!(Arc::ptr_eq(
            &first_text,
            vm.text_galley.galley.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            &first_gutter,
            vm.gutter.galley.as_ref().unwrap()
        ));

        // Editing invalidates the text galley immediately on the next layout.
        vm.apply_disk_text("fn main() {\n    let x = 1;\n}\n".into(), None);
        frame(vm);
        assert!(!Arc::ptr_eq(
            &first_text,
            vm.text_galley.galley.as_ref().unwrap()
        ));
        assert!(!Arc::ptr_eq(
            &first_gutter,
            vm.gutter.galley.as_ref().unwrap()
        ));
        assert_eq!(
            vm.text_galley.galley.as_ref().unwrap().text(),
            "fn main() {\n    let x = 1;\n}\n"
        );
    }

    /// egui rebuilds its font atlas the frame after a theme switch; a galley kept from before
    /// then draws the wrong glyphs.
    #[test]
    fn kept_galleys_are_laid_out_again_when_the_font_atlas_is_rebuilt() {
        let ctx = egui::Context::default();
        ctx.set_theme(egui::Theme::Dark);
        let mut ed = Editors::default();
        let id = ed.create(
            Some(PathBuf::from("/tmp/xade-nope/a.md")),
            "# Title\n\ntext\n".into(),
        );
        let vm = ed.map.get_mut(&id).unwrap();
        let mut cache = CommonMarkCache::default();
        let mut frame = |vm: &mut EditorVm, switch_to: Option<egui::Theme>| {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                if let Some(theme) = switch_to {
                    ui.ctx().set_theme(theme);
                    // The windows drawn after the menu already have the new style.
                    ui.set_style(ui.ctx().global_style());
                }
                show(ui, vm, &mut cache, false, false, TextOptions::default());
            })
            .drop_without_applying_deltas();
            (
                Arc::clone(vm.text_galley.galley.as_ref().unwrap()),
                Arc::clone(vm.gutter.galley.as_ref().unwrap()),
            )
        };
        frame(vm, None);
        // As from the menu: the theme changes mid-frame, so this frame still has the old atlas.
        let (text, gutter) = frame(vm, Some(egui::Theme::Light));
        let (new_text, new_gutter) = frame(vm, None);
        assert!(!Arc::ptr_eq(&text, &new_text), "stale text galley");
        assert!(!Arc::ptr_eq(&gutter, &new_gutter), "stale gutter galley");
        // Kept again once the atlas is stable.
        let (last_text, last_gutter) = frame(vm, None);
        assert!(Arc::ptr_eq(&new_text, &last_text));
        assert!(Arc::ptr_eq(&new_gutter, &last_gutter));
    }

    #[test]
    fn a_view_switch_waits_until_its_overlay_is_on_screen() {
        let ctx = egui::Context::default();
        let mut ed = Editors::default();
        let id = ed.create(Some(PathBuf::from("/tmp/xade-nope/a.md")), "# T\n".into());
        let vm = ed.map.get_mut(&id).unwrap();
        let mut cache = CommonMarkCache::default();
        let mut frame = |vm: &mut EditorVm| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                show(ui, vm, &mut cache, false, false, TextOptions::default());
            });
            out.textures_delta.clear();
            out.shapes.iter().any(|c| {
                matches!(&c.shape, egui::Shape::Text(t) if t.galley.text() == "Loading preview…")
            })
        };
        frame(vm);
        // What a click on the header's Preview button leaves behind.
        vm.switching = Some(ctx.cumulative_frame_nr());
        assert!(frame(vm) && !vm.preview, "the overlay comes first");
        assert!(frame(vm) && vm.preview, "then the switch, still covered");
        assert!(!frame(vm) && vm.switching.is_none());
    }

    #[test]
    fn a_large_file_is_highlighted_off_thread_once_per_theme() {
        let ctx = egui::Context::default();
        ctx.set_theme(egui::Theme::Dark);
        let mut ed = Editors::default();
        let text = "# Title\n\nsome **text**\n".repeat(600);
        assert!(text.len() > highlight::INLINE_HIGHLIGHT_BYTES);
        let id = ed.create(Some(PathBuf::from("/tmp/xade-nope/a.md")), text);
        let vm = ed.map.get_mut(&id).unwrap();
        let mut cache = CommonMarkCache::default();
        let mut frame = |vm: &mut EditorVm| {
            let mut job = None;
            ctx.run_ui(egui::RawInput::default(), |ui| {
                job = show(ui, vm, &mut cache, false, false, TextOptions::default()).highlight;
            })
            .drop_without_applying_deltas();
            job
        };
        let job = frame(vm).expect("asked for");
        assert!(vm.text_galley.galley.is_none(), "drawn before it is ready");
        assert!(frame(vm).is_none(), "asked for once");
        vm.highlighted(job.run().unwrap());
        assert!(frame(vm).is_none() && vm.text_galley.galley.is_some());
        // Away in the preview long enough for egui to drop its layouts, then back.
        vm.preview = true;
        for _ in 0..3 {
            frame(vm);
        }
        vm.preview = false;
        assert!(frame(vm).is_none(), "highlighted again after the preview");
        // Another theme needs other colors.
        ctx.set_theme(egui::Theme::Light);
        assert!(frame(vm).is_some(), "not asked for in the new theme");
    }

    #[test]
    fn typing_in_a_large_file_stays_interactive_and_updates_incrementally() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut ed = Editors::default();
        let text = "# Title\n\nsome **text** on a line\n".repeat(400);
        assert!(text.len() > highlight::INLINE_HIGHLIGHT_BYTES);
        let id = ed.create(Some(PathBuf::from("/tmp/xade-nope/big.md")), text);
        let vm = ed.map.get_mut(&id).unwrap();
        let mut cache = CommonMarkCache::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));

        // Initial highlight off-thread, then draw once.
        let mut initial_job = None;
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                initial_job =
                    show(ui, vm, &mut cache, false, true, TextOptions::default()).highlight;
            },
        )
        .drop_without_applying_deltas();
        vm.highlighted(initial_job.expect("initial job").run().unwrap());

        // Draw one frame so the TextEdit lays out its rect before clicking to focus it.
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let out = show(ui, vm, &mut cache, false, true, TextOptions::default());
                assert!(out.highlight.is_none());
            },
        )
        .drop_without_applying_deltas();

        // Click inside the editor body to focus the text box, then verify normal keystrokes
        // neither trigger a full off-thread reload nor show a loading overlay.
        let click = egui::pos2(200.0, 120.0);
        for pressed in [true, false] {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(click));
            input.events.push(egui::Event::PointerButton {
                pos: click,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            ctx.run_ui(input, |ui| {
                let out = show(ui, vm, &mut cache, false, true, TextOptions::default());
                assert!(out.highlight.is_none());
            })
            .drop_without_applying_deltas();
        }

        for ch in ["x", "y", "z"] {
            let before_len = vm.text.len();
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.push(egui::Event::Text(ch.into()));
            let out = ctx.run_ui(input, |ui| {
                let res = show(ui, vm, &mut cache, false, true, TextOptions::default());
                assert!(
                    res.highlight.is_none(),
                    "ordinary typing should converge inline without a background job"
                );
            });
            let has_overlay = out.shapes.iter().any(
                |c| matches!(&c.shape, egui::Shape::Text(t) if t.galley.text() == "Loading file…"),
            );
            out.drop_without_applying_deltas();
            assert!(!has_overlay, "typing must not show a loading overlay");
            assert_eq!(vm.text.len(), before_len + 1);
            assert!(vm.dirty);
            assert_eq!(vm.text_galley.galley.as_ref().unwrap().text(), vm.text);
        }

        // Opening a multiline fence near the top of a large file stays interactive (no loading
        // overlay); if propagation exceeds the inline budget, the continuation job finishes the
        // tail cleanly.
        let mut cont = None;
        for ch in ["`", "`", "`"] {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.push(egui::Event::Text(ch.into()));
            let out = ctx.run_ui(input, |ui| {
                let res = show(ui, vm, &mut cache, false, true, TextOptions::default());
                if res.highlight.is_some() {
                    cont = res.highlight;
                }
            });
            let has_overlay = out.shapes.iter().any(
                |c| matches!(&c.shape, egui::Shape::Text(t) if t.galley.text() == "Loading file…"),
            );
            out.drop_without_applying_deltas();
            assert!(
                !has_overlay,
                "multiline edit must not show a loading overlay"
            );
        }
        if let Some(job) = cont {
            if let Some(done) = job.run() {
                vm.highlighted(done);
            }
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    let res = show(ui, vm, &mut cache, false, true, TextOptions::default());
                    assert!(res.highlight.is_none());
                },
            )
            .drop_without_applying_deltas();
        }
    }

    /// Keystroke cost while typing into a ~50 KB markdown file; run with `--ignored --nocapture`.
    #[test]
    #[ignore = "measurement, run on --release"]
    fn bench_editor_typing_large_markdown() {
        let path = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../plans/performance_and_scroll_plan.md"
        ));
        let text = std::fs::read_to_string(path).unwrap_or_else(|_| {
            "# Section\n\nParagraph with **bold** and `code`.\n\n```rust\nfn f() {}\n```\n\n"
                .repeat(700)
        });
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut ed = Editors::default();
        let id = ed.create(Some(PathBuf::from("/tmp/xade-nope/plan.md")), text.clone());
        let vm = ed.map.get_mut(&id).unwrap();
        let mut cache = CommonMarkCache::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));

        // Initial highlight off-thread, then initial layout + click to focus.
        let mut initial_job = None;
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                initial_job =
                    show(ui, vm, &mut cache, false, true, TextOptions::default()).highlight;
            },
        )
        .drop_without_applying_deltas();
        if let Some(job) = initial_job {
            vm.highlighted(job.run().unwrap());
        }
        let mut step = |events: Vec<egui::Event>| -> Duration {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let t = Instant::now();
            ctx.run_ui(input, |ui| {
                show(ui, vm, &mut cache, false, true, TextOptions::default());
            })
            .drop_without_applying_deltas();
            t.elapsed()
        };
        let initial_layout = step(Vec::new());
        let click = egui::pos2(200.0, 120.0);
        step(vec![
            egui::Event::PointerMoved(click),
            egui::Event::PointerButton {
                pos: click,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        step(vec![
            egui::Event::PointerMoved(click),
            egui::Event::PointerButton {
                pos: click,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);

        let mut char_times = Vec::new();
        for ch in "hello world".chars() {
            char_times.push(step(vec![egui::Event::Text(ch.to_string())]));
        }
        let enter_time = step(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        let mut fence_times = Vec::new();
        for ch in ["`", "`", "`"] {
            fence_times.push(step(vec![egui::Event::Text(ch.into())]));
        }
        char_times.sort();
        let med = char_times[char_times.len() / 2];
        let max = *char_times.last().unwrap();
        println!(
            "typing in {} KB ({} lines): initial_layout={initial_layout:?}, char median={med:?} max={max:?}, enter={enter_time:?}, fence={fence_times:?}",
            text.len() / 1024,
            text.lines().count()
        );
    }

    /// Frame cost of a 500-line JSON file with whitespace shown; see `crate::bench`.
    #[test]
    #[ignore = "measurement, run on --release"]
    fn bench_editor_500_line_json_whitespace() {
        let mut text = String::from("{\n");
        for i in 0..498 {
            text.push_str(&format!(
                "        \"key_{i}\": {{ \"name\": \"value {i}\", \"n\": {i} }},\n"
            ));
        }
        text.push_str("}\n");
        let mut ed = Editors::default();
        let id = ed.create(Some(PathBuf::from("/tmp/xade-nope/settings.json")), text);
        let vm = ed.map.get_mut(&id).unwrap();
        let mut cache = CommonMarkCache::default();
        crate::bench::frames("editor 500-line json", egui::vec2(900.0, 900.0), |ui| {
            show(ui, vm, &mut cache, false, false, MARKED);
        });
    }

    /// Frame cost of a ~500-line markdown file in Preview (headings, prose, tables, code blocks).
    #[test]
    #[ignore = "measurement, run on --release"]
    fn bench_markdown_preview_500_lines() {
        let mut text = String::from("# Performance Plan\n\n");
        for i in 0..25 {
            text.push_str(&format!(
                "## Section {i}\n\nParagraph {i} describing **important** invariants and `code_span_{i}` details across windows.\n\n\
                 - Item A for section {i}\n- Item B with a longer explanation of behavior\n\n\
                 | Metric | Before | After |\n|---|---:|---:|\n| Frame {i} | 13.1 ms | 0.11 ms |\n| Scan {i} | 13.3 ms | 0.1 ms |\n\n\
                 ```rust\nfn section_{i}(x: usize) -> usize {{\n    let y = x.saturating_add({i});\n    println!(\"val={{y}}\");\n    y\n}}\n```\n\n"
            ));
        }
        let mut ed = Editors::default();
        let id = ed.create(Some(PathBuf::from("/tmp/xade-nope/plan.md")), text);
        let vm = ed.map.get_mut(&id).unwrap();
        vm.preview = true;
        let mut cache = crate::chat::rich::markdown::new_cache();
        let size = egui::vec2(900.0, 900.0);
        crate::bench::frames("markdown preview ~500 lines", size, |ui| {
            show(ui, vm, &mut cache, false, false, TextOptions::default());
        });
    }

    #[test]
    fn renders_a_2000_line_file_headless() {
        let mut ed = Editors::default();
        for (name, preview) in [
            ("a.rs", false),
            ("b.md", false),
            ("c.md", true),
            ("d.xyz", false),
            ("e.tsx", false),
            ("Dockerfile", false),
        ] {
            let id = ed.create(
                Some(PathBuf::from(format!("/tmp/xade-nope/{name}"))),
                long_text(),
            );
            let vm = ed.map.get_mut(&id).unwrap();
            vm.preview = preview;
            frames(vm, 3);
            vm.collapsed = true;
            frames(vm, 2);
        }
        let id = ed.create(None, String::new());
        let vm = ed.map.get_mut(&id).unwrap();
        assert_eq!(vm.title(), "Untitled-1.md");
        vm.disk_changed = true;
        frames(vm, 2);
    }

    #[test]
    fn extended_syntax_set_covers_common_languages() {
        for token in [
            "ts",
            "tsx",
            "toml",
            "swift",
            "kt",
            "Dockerfile",
            "tf",
            "vue",
            "svelte",
            "zig",
            "proto",
        ] {
            assert!(
                SYNTAX.ps.find_syntax_by_extension(token).is_some(),
                "{token}"
            );
        }
    }

    #[test]
    fn close_modal_renders_headless() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        for _ in 0..2 {
            ctx.run_pass(egui::RawInput::default(), |ctx| {
                assert!(close_modal(ctx, "a.md").is_none());
            })
            .drop_without_applying_deltas();
        }
    }

    #[test]
    fn atomic_write_replaces_the_file_and_leaves_no_temp() {
        let dir = std::env::temp_dir().join(format!("xade-ed-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.md");
        write_atomic(&path, "one").unwrap();
        write_atomic(&path, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert!(read_file(&dir.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_disk_skips_unchanged_files_reads_clean_ones_and_flags_dirty_ones() {
        let dir = std::env::temp_dir().join(format!("xade-ed-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.md");
        std::fs::write(&path, "one").unwrap();
        let mut ed = Editors::default();
        let id = ed.create(Some(path.clone()), "one".into());
        let vm = ed.map.get_mut(&id).unwrap();
        let job = |vm: &EditorVm| DiskJob {
            id,
            path: path.clone(),
            known: vm.disk_mtime,
            image: false,
            dirty: vm.dirty,
        };
        assert!(check_disk(job(vm)).is_none(), "unchanged mtime");
        vm.disk_mtime = Some(SystemTime::UNIX_EPOCH);
        std::fs::write(&path, "two").unwrap();
        let (got, mtime, change) = check_disk(job(vm)).unwrap();
        assert_eq!(got, id);
        let DiskChange::Text { text } = change else {
            panic!("expected text");
        };
        vm.apply_disk_text(text.unwrap(), Some(mtime));
        assert_eq!(vm.text, "two");
        assert!(!vm.disk_changed && !vm.dirty);
        assert!(check_disk(job(vm)).is_none(), "the new mtime is known");
        vm.dirty = true;
        vm.disk_mtime = Some(SystemTime::UNIX_EPOCH);
        let change = check_disk(job(vm)).unwrap().2;
        assert!(matches!(change, DiskChange::ChangedWhileDirty));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_paths_are_recognized_case_insensitively() {
        for name in [
            "a.png", "b.PNG", "c.jpg", "d.JPEG", "e.gif", "f.webp", "g.bmp", "h.ico",
        ] {
            assert!(is_image_path(Path::new(name)), "{name}");
        }
        for name in ["a.rs", "README.md", "Makefile", "diagram.svg", "data.bin"] {
            assert!(!is_image_path(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn read_entry_decodes_raster_formats_and_rejects_bad_or_oversized_images() {
        let dir = std::env::temp_dir().join(format!("xade-img-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let rgba = image::RgbaImage::from_pixel(4, 3, image::Rgba([20, 140, 220, 255]));
        let rgb = image::RgbImage::from_pixel(4, 3, image::Rgb([20, 140, 220]));
        for (name, format, use_rgb) in [
            ("a.png", image::ImageFormat::Png, false),
            ("b.jpg", image::ImageFormat::Jpeg, true),
            ("c.gif", image::ImageFormat::Gif, false),
            ("d.webp", image::ImageFormat::WebP, false),
            ("e.bmp", image::ImageFormat::Bmp, true),
            ("f.ico", image::ImageFormat::Ico, false),
        ] {
            let p = dir.join(name);
            if use_rgb {
                rgb.save_with_format(&p, format).unwrap();
            } else {
                rgba.save_with_format(&p, format).unwrap();
            }
            match read_entry(&p).unwrap() {
                FileContent::Image(img) => assert_eq!(img.size, [4, 3], "{name}"),
                FileContent::Text(_) => panic!("expected image for {name}"),
            }
        }

        let txt = dir.join("note.txt");
        std::fs::write(&txt, "hello").unwrap();
        assert!(matches!(read_entry(&txt), Ok(FileContent::Text(s)) if s == "hello"));

        let corrupt = dir.join("broken.png");
        std::fs::write(&corrupt, b"not a png").unwrap();
        assert!(read_entry(&corrupt).is_err());

        let huge = dir.join("huge.png");
        std::fs::File::create(&huge)
            .unwrap()
            .set_len(MAX_IMAGE_BYTES + 1)
            .unwrap();
        assert!(matches!(read_entry(&huge), Err(e) if e.contains("larger than")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_window_uploads_texture_and_reloads_on_mtime_change() {
        let dir = std::env::temp_dir().join(format!("xade-imgvm-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pic.png");
        std::fs::write(&path, b"placeholder").unwrap();

        let mut ed = Editors::default();
        let pixels = egui::ColorImage::filled([64, 32], egui::Color32::from_rgb(10, 20, 30));
        let id = ed.create_image(path.clone(), pixels);
        let vm = ed.map.get_mut(&id).unwrap();
        assert!(vm.is_image());
        assert!(vm.image.as_ref().unwrap().pending.is_some());

        frames(vm, 2);
        let img = vm.image.as_ref().unwrap();
        assert!(img.pending.is_none(), "uploaded and cleared");
        assert!(img.texture.is_some());

        vm.image.as_mut().unwrap().actual_size = true;
        frames(vm, 2);

        // Unchanged mtime needs no reload; a changed one is decoded by the check.
        let job = |vm: &EditorVm| DiskJob {
            id,
            path: path.clone(),
            known: vm.disk_mtime,
            image: true,
            dirty: false,
        };
        assert!(check_disk(job(vm)).is_none());
        vm.disk_mtime = Some(SystemTime::UNIX_EPOCH);
        let change = check_disk(job(vm)).unwrap().2;
        assert!(
            matches!(change, DiskChange::Image { pixels: Err(_) }),
            "placeholder bytes"
        );

        vm.image.as_mut().unwrap().reloading = true;
        vm.set_image(egui::ColorImage::filled([128, 64], egui::Color32::WHITE));
        let img = vm.image.as_ref().unwrap();
        assert_eq!(img.size, [128, 64]);
        assert!(img.actual_size, "zoom choice kept across reloads");
        assert!(!img.reloading);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
