//! Bottom status bar: active providers, the git state of the active directory, and the Support
//! Xade Code button.

use std::time::{Duration, Instant};

use egui::{Align, Layout, RichText};
use xade_runtime::GitState;

use crate::app::dialogs::update::UpdatePhase;
use crate::app::App;
use crate::settings::{keymap, theme, update};
use crate::ui::controls;
use crate::ui::icons;

/// Side of the GitHub mark at the right edge.
const GITHUB_SIZE: f32 = 18.0;

/// Width reserved for the FPS text, wide enough for "~999+ fps" in any font.
const FPS_SLOT_WIDTH: f32 = 64.0;

/// A gap longer than this between frames means the UI was idle, not animating.
const IDLE_GAP: Duration = Duration::from_millis(250);

/// Short gaps in a row before the meter reads the frame rate rather than the capacity.
const ANIMATING_AFTER: u32 = 3;

/// The shown number changes at most this often, so it can be read.
const FPS_REFRESH: Duration = Duration::from_millis(500);

/// Frame rate readout. Xade Code only repaints on demand, so an idle UI has no rate: while frames
/// follow each other it shows the measured rate, otherwise the rate it could sustain
/// (1 / the last frame's CPU time, prefixed "~").
pub struct FpsMeter {
    last_start: Option<Instant>,
    /// Gap between frame starts, smoothed while frames keep coming.
    gap: Duration,
    /// Frames in a row that came within `IDLE_GAP` of the one before.
    short: u32,
    /// CPU time of the last frame, smoothed.
    work: Duration,
    started: Option<Instant>,
    /// The text on screen and when it was set; see `FPS_REFRESH`.
    shown: String,
    shown_at: Option<Instant>,
}

impl FpsMeter {
    pub fn new() -> Self {
        FpsMeter {
            last_start: None,
            gap: IDLE_GAP,
            short: 0,
            work: Duration::ZERO,
            started: None,
            shown: String::new(),
            shown_at: None,
        }
    }

    pub fn frame_start(&mut self, now: Instant) {
        if let Some(prev) = self.last_start {
            let dt = now.saturating_duration_since(prev);
            if dt < IDLE_GAP {
                self.short += 1;
                self.gap = if self.short == 1 {
                    dt
                } else {
                    self.gap.mul_f32(0.8) + dt.mul_f32(0.2)
                };
            } else {
                self.short = 0;
                self.gap = dt;
            }
        }
        self.last_start = Some(now);
        self.started = Some(now);
    }

    pub fn frame_end(&mut self, now: Instant) {
        let Some(start) = self.started.take() else {
            return;
        };
        let took = now.saturating_duration_since(start);
        self.work = if self.work.is_zero() {
            took
        } else {
            self.work.mul_f32(0.8) + took.mul_f32(0.2)
        };
        if self
            .shown_at
            .is_none_or(|at| now.saturating_duration_since(at) >= FPS_REFRESH)
        {
            self.shown = self.current();
            self.shown_at = Some(now);
        }
    }

    /// "120 fps" while animating, "~900 fps" (capacity) when idle; empty before a frame ran.
    pub fn label(&self) -> String {
        self.shown.clone()
    }

    fn current(&self) -> String {
        if self.last_start.is_none() {
            return String::new();
        }
        // A wakeup or two (two messages a millisecond apart) is not an animation.
        if self.short >= ANIMATING_AFTER {
            return format!("{} fps", fps_text(1.0 / self.gap.as_secs_f32().max(1e-4)));
        }
        if self.work.is_zero() {
            return String::new();
        }
        format!("~{} fps", fps_text(1.0 / self.work.as_secs_f32().max(1e-4)))
    }
}

/// At most three digits; anything above 999 reads "999+".
fn fps_text(fps: f32) -> String {
    let n = fps.round();
    if n > 999.0 {
        "999+".into()
    } else {
        format!("{n}")
    }
}

/// Where the missing-git hint sends users.
pub(crate) const GIT_DOWNLOAD_URL: &str = "https://git-scm.com/downloads";

/// What the user clicked in the bottom status bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    None,
    Status,
    Git,
    /// The icon that opens the Git window.
    GitWindow,
    Support,
    Update,
}

/// Draws the bar and reports which section, if any, was clicked.
pub fn show(app: &App, ui: &mut egui::Ui) -> Click {
    let t = &crate::i18n::t().windows;
    let mut clicked = Click::None;
    let frame = egui::Frame::new()
        .fill(theme::bg_status())
        .inner_margin(egui::Margin::symmetric(12, 4));
    egui::Panel::bottom("status_bar")
        .frame(frame)
        .show(ui, |ui| {
            let area = ui.max_rect();
            ui.horizontal(|ui| {
                clicked = left(app, ui);
                let left_end = ui.min_rect().right();
                let mut right_start = area.right() - GITHUB_SIZE - 8.0;
                if app.config.show_fps {
                    right_start -= FPS_SLOT_WIDTH + 8.0;
                }
                if let Some(version) = app
                    .update_status
                    .as_ref()
                    .and_then(update::UpdateStatus::available_version)
                {
                    let restart = app.update_modal.phase == UpdatePhase::Done;
                    if update_badge(ui, area, left_end, right_start, version, restart) {
                        clicked = Click::Update;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if support_button(ui, t.menu_support) {
                        clicked = Click::Support;
                    }
                    if app.config.show_fps {
                        // A fixed-width slot so the number never shifts anything.
                        ui.allocate_ui_with_layout(
                            egui::vec2(FPS_SLOT_WIDTH, ui.spacing().interact_size.y),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                ui.set_min_width(FPS_SLOT_WIDTH);
                                ui.label(
                                    RichText::new(app.fps.label())
                                        .small()
                                        .color(theme::text_muted()),
                                )
                                .on_hover_text(t.bar_fps_tip);
                            },
                        );
                    }
                });
            });
        });
    clicked
}

/// The icon and label before the git section that opens the Git window.
fn git_window_button(ui: &mut egui::Ui, label: &str, tip: &str) -> bool {
    let resp = ui.add(
        egui::Label::new(
            RichText::new(icons::with(icons::GIT_BRANCH, label))
                .small()
                .color(theme::text_muted()),
        )
        .selectable(false)
        .sense(egui::Sense::click()),
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
}

/// GitHub's mark, opening the Support Xade Code modal.
fn support_button(ui: &mut egui::Ui, label: &str) -> bool {
    let Some(mark) = crate::chat::conversation::github_mark(ui.ctx()) else {
        return false;
    };
    let image = egui::Image::new(&mark)
        .fit_to_exact_size(egui::Vec2::splat(GITHUB_SIZE))
        .tint(theme::text_muted())
        .alt_text(label)
        .sense(egui::Sense::click());
    ui.add(image)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
        .clicked()
}

/// Clickable update pill centered in the status bar when room permits, clamped into the gap
/// between the left cluster and what sits at the right edge so it never overlaps either.
fn update_badge(
    ui: &mut egui::Ui,
    area: egui::Rect,
    left_end: f32,
    right_start: f32,
    version: &str,
    restart: bool,
) -> bool {
    let t = &crate::i18n::t().windows;
    let id = egui::Id::unique("status_update_badge_width");
    let width = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(170.0);
    let lo = left_end + 12.0;
    let hi = right_start - 12.0;
    if hi - lo < width {
        return false;
    }
    let half = width / 2.0;
    let x = area.center().x.clamp(lo + half, hi - half);
    let rect = egui::Rect::from_center_size(
        egui::pos2(x, area.center().y),
        egui::vec2(width, area.height()),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let label = if restart {
        (t.bar_update_restart)(version)
    } else {
        (t.bar_update_available)(version)
    };
    let btn = egui::Button::new(RichText::new(&label).small().color(theme::text()))
        .fill(theme::bg_button())
        .stroke(egui::Stroke::new(1.0, theme::border_strong()))
        .corner_radius(controls::BADGE_RADIUS);
    let resp = child
        .add(btn)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text((t.bar_update_tip)(version));
    let actual = resp.rect.width();
    if (actual - width).abs() > 1.0 {
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(id, actual));
    resp.clicked()
}

/// One green dot and name per available provider; any other (missing, failing, still
/// checking) is left out here and listed in the Status modal. Returns true when clicked.
fn providers(app: &App, ui: &mut egui::Ui) -> bool {
    let start = ui.cursor().min;
    let mut any = false;
    for p in app.providers.iter().filter(|p| app.available(p.id())) {
        any = true;
        let text = match p.account_label() {
            Some(label) => format!("{} ({label})", p.display_name()),
            None => p.display_name().to_string(),
        };
        ui.add(
            egui::Label::new(RichText::new("\u{25CF}").size(8.0).color(theme::ok()))
                .selectable(false),
        );
        ui.add(
            egui::Label::new(RichText::new(text).small().color(theme::text_muted()))
                .selectable(false),
        );
    }
    if !any {
        return false;
    }
    let rect = egui::Rect::from_min_max(
        egui::pos2(start.x, ui.max_rect().top()),
        egui::pos2(ui.min_rect().right(), ui.max_rect().bottom()),
    );
    ui.interact(
        rect,
        egui::Id::unique("status_providers_section"),
        egui::Sense::click(),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .on_hover_text(crate::i18n::t().windows.bar_provider_status)
    .clicked()
}

/// The providers, the directory name and its git state; reports which section was clicked.
fn left(app: &App, ui: &mut egui::Ui) -> Click {
    let t = &crate::i18n::t().windows;
    let muted = |s: String| RichText::new(s).small().color(theme::text_muted());
    let mut clicked = if providers(app, ui) {
        Click::Status
    } else {
        Click::None
    };
    if let Some(first) = app.chord.pending(Instant::now()) {
        let first = keymap::stroke_label(&first, cfg!(target_os = "macos"));
        ui.label(muted(format!("{first} \u{2026}")));
    }
    if let Some(warning) = app.warning_text() {
        ui.label(muted(warning.to_string()));
    }
    let Some(dir) = app.active_dir() else {
        // Reachable with or without a directory.
        if git_window_button(ui, t.bar_git_repos, t.bar_git_window_tip) {
            clicked = Click::GitWindow;
        }
        ui.label(muted(t.bar_no_directory.into()));
        return clicked;
    };
    let name = dir.file_name().map_or_else(
        || dir.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    ui.label(muted(name));
    if git_window_button(ui, t.bar_git_repos, t.bar_git_window_tip) {
        clicked = Click::GitWindow;
    }
    match app.git.get(&dir) {
        None => {}
        Some(GitState::NotARepo) => {
            ui.label(muted(t.bar_not_a_repo.into()));
        }
        Some(GitState::GitMissing) => {
            let hint = RichText::new(t.bar_git_missing)
                .small()
                .color(theme::warn());
            let resp = ui
                .add(
                    egui::Label::new(hint)
                        .selectable(false)
                        .sense(egui::Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text((t.bar_git_missing_tip)(GIT_DOWNLOAD_URL));
            if resp.clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(GIT_DOWNLOAD_URL));
            }
        }
        Some(GitState::Repo {
            branch,
            detached_sha,
            has_upstream,
            ahead,
            behind,
            staged,
            modified,
            untracked,
            ..
        }) => {
            let start = ui.cursor().min;
            let head = match (branch, detached_sha) {
                (Some(b), _) => b.clone(),
                (None, Some(sha)) => (t.bar_git_detached)(sha),
                (None, None) => t.bar_git_unknown.into(),
            };
            let label = |ui: &mut egui::Ui, text: String, color: egui::Color32| {
                ui.add(
                    egui::Label::new(RichText::new(text).small().color(color)).selectable(false),
                );
            };
            label(ui, (t.bar_git_head)(&head), theme::text_muted());
            if *has_upstream {
                let up_color = if *ahead > 0 {
                    theme::warn()
                } else {
                    theme::text_muted()
                };
                let down_color = if *behind > 0 {
                    theme::warn()
                } else {
                    theme::text_muted()
                };
                label(ui, format!("\u{2191}{ahead}"), up_color);
                label(ui, format!("\u{2193}{behind}"), down_color);
            }
            let changes = [
                (*staged, t.bar_git_staged),
                (*modified, t.bar_git_modified),
                (*untracked, t.bar_git_untracked),
            ]
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, l)| format!("{n} {l}"))
            .collect::<Vec<_>>();
            if changes.is_empty() {
                label(ui, t.bar_git_clean.into(), theme::text_muted());
            } else {
                label(ui, changes.join("  "), theme::warn());
            }
            // One hit area over the branch, upstream and change labels.
            let rect = egui::Rect::from_min_max(
                egui::pos2(start.x, ui.max_rect().top()),
                egui::pos2(ui.min_rect().right(), ui.max_rect().bottom()),
            );
            let resp = ui
                .interact(
                    rect,
                    egui::Id::unique("status_git_section"),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(t.bar_review_changes);
            if resp.clicked() {
                clicked = Click::Git;
            }
        }
    }
    clicked
}

/// A provider that reports a fixed account label, for tests.
#[cfg(test)]
pub(crate) struct LabelledProvider(pub &'static str);

#[cfg(test)]
impl xade_core::AgentProvider for LabelledProvider {
    fn id(&self) -> xade_core::ProviderId {
        xade_core::ProviderId::Claude
    }
    fn display_name(&self) -> &'static str {
        "Claude"
    }
    fn models(&self) -> Vec<xade_core::ModelOption> {
        Vec::new()
    }
    fn default_model(&self) -> String {
        String::new()
    }
    fn effort_levels(&self) -> Vec<xade_core::Effort> {
        Vec::new()
    }
    fn preflight(&self) -> Result<(), xade_core::ProviderError> {
        Ok(())
    }
    fn account_label(&self) -> Option<String> {
        Some(self.0.into())
    }
    fn spawn(
        &self,
        _cfg: xade_core::SpawnConfig,
    ) -> Result<xade_core::SessionHandle, xade_core::ProviderError> {
        Err(xade_core::ProviderError::NotInstalled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xade_runtime::git::parse_porcelain_v2;

    /// `(text, rect)` of everything the bar draws for `porcelain` in a directory named `name`.
    fn bar(porcelain: &str, name: &str, width: f32) -> Vec<(String, egui::Rect)> {
        bar_with(porcelain, name, width, None, false)
    }

    /// As `bar`, optionally with a warning and a provider labelled `a-long-account-label`.
    fn bar_with(
        porcelain: &str,
        name: &str,
        width: f32,
        warning: Option<&str>,
        provider: bool,
    ) -> Vec<(String, egui::Rect)> {
        bar_state(
            parse_porcelain_v2(porcelain),
            name,
            width,
            warning,
            provider,
        )
    }

    /// As `bar_with`, for a given git state.
    #[allow(clippy::unwrap_used)]
    fn bar_state(
        state: xade_runtime::GitState,
        name: &str,
        width: f32,
        warning: Option<&str>,
        provider: bool,
    ) -> Vec<(String, egui::Rect)> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-bar-{}", uuid::Uuid::new_v4()));
        let root = dir.join(name);
        std::fs::create_dir_all(&root).unwrap();
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        app.home.workspaces.push(xade_core::Workspace {
            id: xade_core::WorkspaceId::new(),
            root_path: root.clone(),
            display_name: name.into(),
            last_opened_at: time::OffsetDateTime::now_utc(),
            is_open: true,
        });
        app.git.insert(root, state);
        if provider {
            app.providers = vec![std::sync::Arc::new(LabelledProvider(
                "a-long-account-label",
            ))];
        }
        if let Some(w) = warning {
            app.warn(w);
        }
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 760.0),
            )),
            ..Default::default()
        };
        let run = || {
            let mut out = ctx.run_ui(input(), |ui| {
                show(&app, ui);
            });
            out.textures_delta.clear();
            out
        };
        run();
        let out = run();
        let _ = std::fs::remove_dir_all(&dir);
        fn walk(s: &egui::Shape, v: &mut Vec<(String, egui::Rect)>) {
            match s {
                egui::Shape::Text(t) => v.push((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                egui::Shape::Vec(l) => l.iter().for_each(|s| walk(s, v)),
                _ => {}
            }
        }
        let mut v = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut v));
        v
    }

    #[test]
    fn a_missing_git_shows_a_friendly_hint_instead_of_a_repo_state() {
        let texts = bar_state(
            xade_runtime::GitState::GitMissing,
            "w",
            crate::MIN_WINDOW_SIZE[0],
            None,
            false,
        );
        assert!(
            texts
                .iter()
                .any(|(t, _)| t.starts_with("Git is not installed")),
            "{texts:?}"
        );
        assert!(!texts.iter().any(|(t, _)| t.starts_with("git: ")));
    }

    /// The branch (or detached head) and the change counts both show, branch first, whatever
    /// the repo state and however long the directory name.
    #[test]
    fn branch_shows_next_to_the_change_counts() {
        const OID: &str = "# branch.oid 0123456789abcdef0123456789abcdef01234567\n";
        let cases = [
            ("# branch.oid (initial)\n# branch.head main\n? a\n? b\n? c\n", "git: main"),
            (
                &format!("{OID}# branch.head feat/x\n# branch.upstream origin/feat/x\n# branch.ab +1 -0\n? a\n? b\n? c\n"),
                "git: feat/x",
            ),
            (&format!("{OID}# branch.head (detached)\n? a\n? b\n? c\n"), "git: detached @ 0123456"),
        ];
        let long = "a-rather-long-workspace-directory-name-for-a-checkout";
        for (porcelain, head) in cases {
            for name in ["w", long] {
                let texts = bar(porcelain, name, crate::MIN_WINDOW_SIZE[0]);
                let at = |needle: &str| texts.iter().find(|(t, _)| t == needle).map(|(_, r)| *r);
                let (h, c) = (at(head), at("3 untracked"));
                assert!(
                    h.is_some() && c.is_some(),
                    "{head:?} / counts missing: {texts:?}"
                );
                assert!(h.unwrap().max.x <= c.unwrap().min.x, "branch after counts");
                assert!(
                    c.unwrap().max.x <= crate::MIN_WINDOW_SIZE[0],
                    "counts clipped"
                );
            }
        }
    }

    #[test]
    fn fps_label_shows_measured_rate_when_animating_and_capacity_when_idle() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut m = FpsMeter::new();
        assert_eq!(m.label(), "");
        m.frame_start(t0);
        m.frame_end(t0 + ms(2));
        // First frame has no previous one: capacity from a 2 ms frame.
        assert_eq!(m.label(), "~500 fps");
        // Frames 10 ms apart: the number is held for 500 ms, then shows the measured 100 fps.
        let frame = |m: &mut FpsMeter, at: u64| {
            m.frame_start(t0 + ms(at));
            m.frame_end(t0 + ms(at + 2));
        };
        for at in (1000..=1100).step_by(10) {
            frame(&mut m, at);
        }
        assert_eq!(m.label(), "~500 fps", "held within the refresh interval");
        for at in (1110..=1600).step_by(10) {
            frame(&mut m, at);
        }
        assert_eq!(m.label(), "100 fps");
        // A long pause means idle again.
        frame(&mut m, 5000);
        assert!(m.label().starts_with('~'), "{}", m.label());
    }

    #[test]
    fn a_brief_wakeup_while_idle_does_not_read_as_a_frame_rate() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut m = FpsMeter::new();
        m.frame_start(t0);
        m.frame_end(t0 + ms(2));
        // Two wakeups 1 ms apart after a pause, past the refresh interval.
        m.frame_start(t0 + ms(1000));
        m.frame_end(t0 + ms(1001));
        m.frame_start(t0 + ms(1002));
        m.frame_end(t0 + ms(1003));
        assert!(
            m.label().starts_with('~'),
            "capacity, not 999+: {}",
            m.label()
        );
    }

    #[test]
    fn fps_text_caps_at_999_plus() {
        assert_eq!(fps_text(999.4), "999");
        assert_eq!(fps_text(1000.0), "999+");
        assert_eq!(fps_text(50_000.0), "999+");
    }

    #[test]
    fn widest_fps_label_fits_its_slot() {
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let mut w = 0.0;
        let out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let g = ui.painter().layout_no_wrap(
                "~999+ fps".into(),
                egui::TextStyle::Small.resolve(ui.style()),
                egui::Color32::WHITE,
            );
            w = g.size().x;
        });
        out.drop_without_applying_deltas();
        assert!(w <= FPS_SLOT_WIDTH, "{w} > {FPS_SLOT_WIDTH}");
    }

    #[test]
    fn the_provider_dot_leads_the_bar() {
        let w = crate::MIN_WINDOW_SIZE[0];
        let texts = bar_with("# branch.oid x\n# branch.head main\n", "w", w, None, true);
        let (_, dot) = texts
            .iter()
            .find(|(t, _)| t == "\u{25CF}")
            .expect("provider dot drawn");
        assert!(dot.min.x < 24.0, "{dot:?}");
    }

    /// The provider names and dot colours the bar draws, with `agy` as Antigravity's preflight.
    #[allow(clippy::unwrap_used)]
    fn provider_bar(
        agy: Option<Result<(), xade_core::ProviderError>>,
    ) -> (Vec<String>, Vec<egui::Color32>) {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-bar-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        app.providers
            .push(std::sync::Arc::new(crate::app::StubProvider::antigravity()));
        if let Some(r) = agy {
            app.home
                .preflight
                .insert(xade_core::ProviderId::Antigravity, r);
        }
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            providers(&app, ui);
        });
        out.textures_delta.clear();
        let _ = std::fs::remove_dir_all(&dir);
        let (mut names, mut dots) = (Vec::new(), Vec::new());
        fn walk(s: &egui::Shape, n: &mut Vec<String>, d: &mut Vec<egui::Color32>) {
            match s {
                egui::Shape::Text(t) if t.galley.text() == "\u{25CF}" => {
                    d.extend(t.galley.job.sections.first().map(|s| s.format.color))
                }
                egui::Shape::Text(t) => n.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, n, d)),
                _ => {}
            }
        }
        out.shapes
            .iter()
            .for_each(|c| walk(&c.shape, &mut names, &mut dots));
        (names, dots)
    }

    #[test]
    fn only_available_providers_show_a_green_dot() {
        use xade_core::ProviderError;
        let (names, dots) = provider_bar(None);
        assert_eq!(names, vec!["Claude", "Antigravity"]);
        assert_eq!(dots, vec![theme::ok(), theme::ok()]);
        for err in [ProviderError::NotLoggedIn, ProviderError::NotInstalled] {
            let (names, dots) = provider_bar(Some(Err(err)));
            assert_eq!(names, vec!["Claude"], "only available providers show");
            assert_eq!(dots, vec![theme::ok()]);
        }
    }

    #[test]
    fn provider_label_git_info_and_warning_do_not_overlap() {
        let w = crate::MIN_WINDOW_SIZE[0];
        let long = "a-rather-long-workspace-directory-name-for-a-checkout";
        let porcelain = "# branch.oid x\n# branch.head feat/some-branch\n? a\n? b\n";
        let texts = bar_with(
            porcelain,
            long,
            w,
            Some("settings.json: invalid value on line 12"),
            true,
        );
        let provider = texts
            .iter()
            .find(|(t, _)| t == "Claude (a-long-account-label)")
            .expect("provider label drawn");
        let mut rects: Vec<_> = texts.iter().filter(|(t, _)| !t.trim().is_empty()).collect();
        assert!(rects.iter().any(|(t, _)| t.contains("settings.json")));
        assert!(rects.iter().any(|(t, _)| t.starts_with("git: ")));
        rects.sort_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x));
        assert_eq!(rects[0].0, "\u{25CF}", "dot leads the bar");
        for pair in rects.windows(2) {
            assert!(
                pair[0].1.max.x <= pair[1].1.min.x + 0.5,
                "{:?} overlaps {:?}",
                pair[0],
                pair[1]
            );
        }
        let at = |what: &dyn Fn(&str) -> bool| rects.iter().position(|(t, _)| what(t)).unwrap();
        let (name, glyph, git) = (
            at(&|t| t == long),
            at(&|t| t.starts_with(icons::GIT_BRANCH)),
            at(&|t| t.starts_with("git: ")),
        );
        assert!(
            name < glyph && glyph < git,
            "the button sits before the git section"
        );
        let last = rects.last().unwrap();
        assert!(last.1.max.x <= w, "{last:?}");
        assert!(provider.1.min.x < 40.0, "{provider:?}");
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn update_badge_appears_near_center_without_overlap() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-bar-upd-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        app.config.show_fps = true;
        app.update_status = Some(update::UpdateStatus::Available(update::ReleaseInfo {
            version: "0.11.0".into(),
            notes: String::new(),
            url: update::INSTALL_URL.into(),
        }));
        let w = crate::MIN_WINDOW_SIZE[0];
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w, 760.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input(), |ui| {
            show(&app, ui);
        });
        out.textures_delta.clear();
        let mut out = ctx.run_ui(input(), |ui| {
            show(&app, ui);
        });
        out.textures_delta.clear();
        let _ = std::fs::remove_dir_all(&dir);
        fn walk(s: &egui::Shape, v: &mut Vec<(String, egui::Rect)>) {
            match s {
                egui::Shape::Text(t) => v.push((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                egui::Shape::Vec(l) => l.iter().for_each(|s| walk(s, v)),
                _ => {}
            }
        }
        let mut texts = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        let (_, badge) = texts
            .iter()
            .find(|(t, _)| t.contains("Update available: v0.11.0"))
            .expect("update badge drawn");
        assert!(
            (badge.center().x - w / 2.0).abs() < 40.0,
            "badge should sit near the center: {badge:?}"
        );
        // The Git window button leads the git section on the left, clear of the badge.
        let (_, git) = texts
            .iter()
            .find(|(t, _)| t.starts_with(icons::GIT_BRANCH))
            .expect("git window button drawn");
        assert!(git.max.x <= badge.min.x, "{git:?} overlaps {badge:?}");
        if let Some((_, fps)) = texts.iter().find(|(t, _)| t.ends_with("fps")) {
            assert!(badge.max.x <= fps.min.x + 0.5, "{badge:?} overlaps {fps:?}");
        }
    }
}
