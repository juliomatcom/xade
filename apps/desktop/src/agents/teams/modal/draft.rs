//! "Draft with AI" in the Instructions tab: a read-only turn (`ManagerCmd::AskReadOnly`) writes
//! the team's instructions from what the user asks, and each new request refines the last draft.
//! Nothing is written until the user takes the draft and saves; closing the dialog stops a turn.

use tokio::sync::{oneshot, watch};
use xade_core::ProviderId;

use super::*;
use crate::app::dialogs::review::initial_choice;
use crate::app::UiMsg;
use crate::chat::composer::{effort_choices, effort_label};
use crate::settings::config;

/// The draft panel's state, kept while the dialog shows the same team.
#[derive(Default)]
pub(crate) struct DraftState {
    /// The panel shows in place of the editor.
    pub(super) open: bool,
    /// What the user is asking for now.
    pub(super) request: String,
    /// What was asked before, oldest first, so a new request refines the draft.
    pub(super) asked: Vec<String>,
    /// The request in flight.
    pub(super) asking: Option<String>,
    pub(super) draft: Option<String>,
    pub(super) error: Option<String>,
    pub(super) provider: Option<ProviderId>,
    pub(super) model_id: String,
    pub(super) effort: Effort,
    /// Stamps each request; an answer for an older one is dropped.
    pub(super) generation: u64,
    /// The turn in flight; aborting it drops its answer, which stops the turn.
    pub(super) running: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for DraftState {
    fn drop(&mut self) {
        self.stop();
    }
}

impl DraftState {
    pub(super) fn stop(&mut self) {
        if let Some(task) = self.running.take() {
            task.abort();
        }
        if let Some(request) = self.asking.take() {
            if self.request.trim().is_empty() {
                self.request = request;
            }
        }
    }

    /// The model's answer for request `generation`; a stale one changes nothing.
    pub(super) fn on_answer(&mut self, generation: u64, answer: Result<String, String>) {
        if generation != self.generation || self.running.is_none() {
            return;
        }
        self.running = None;
        match answer {
            Ok(text) => {
                self.asked.extend(self.asking.take());
                self.draft = Some(unfenced(&text));
                self.error = None;
            }
            Err(e) => {
                self.stop();
                self.error = Some(e);
            }
        }
    }
}

/// `text` without one code fence around all of it, which models like to add.
pub(super) fn unfenced(text: &str) -> String {
    let text = text.trim();
    let inner = text
        .strip_prefix("```")
        .and_then(|rest| rest.split_once('\n'))
        .and_then(|(_, body)| body.trim_end().strip_suffix("```"));
    inner.unwrap_or(text).trim().to_string()
}

/// The whole prompt of one request: the base text, the handles, the instructions as they are, the
/// last draft and everything asked so far.
pub(super) fn draft_prompt(
    base: &str,
    handles: &[String],
    current: &str,
    draft: Option<&str>,
    asked: &[String],
    request: &str,
) -> String {
    let tagged: Vec<String> = handles.iter().map(|h| format!("#{h}")).collect();
    let mut prompt = format!(
        "{}\n\nThe team's members, by handle: {}\n",
        base.trim(),
        tagged.join(", ")
    );
    let current = current.trim();
    if !current.is_empty() {
        prompt.push_str(&format!(
            "\nThe instructions as they are now:\n<instructions>\n{current}\n</instructions>\n"
        ));
    }
    if let Some(draft) = draft.map(str::trim).filter(|d| !d.is_empty()) {
        prompt.push_str(&format!(
            "\nYour last draft, to change as asked:\n<draft>\n{draft}\n</draft>\n"
        ));
    }
    if !asked.is_empty() {
        prompt.push_str("\nWhat the user asked before:\n");
        for earlier in asked {
            prompt.push_str(&format!("- {}\n", earlier.trim()));
        }
    }
    prompt.push_str(&format!("\nThe user's request:\n{}\n", request.trim()));
    prompt
}

impl TeamsModal {
    /// An answer from the runtime for team `team`.
    pub fn on_draft(&mut self, team: TeamId, generation: u64, answer: Result<String, String>) {
        if self.form.as_ref().is_some_and(|f| f.id == team) {
            if let Some(draft) = self.draft.as_mut() {
                draft.on_answer(generation, answer);
            }
        }
    }

    /// Puts the draft in the editor, its blocks given to the members with those handles. It is
    /// not saved until the user saves.
    pub(super) fn use_draft(&mut self) {
        let handles = self.handles();
        let (Some(draft), Some(doc)) = (
            self.draft.as_mut().and_then(|d| d.draft.clone()),
            self.instructions.as_mut(),
        ) else {
            return;
        };
        let mut used = InstructionsDoc::from_loaded(&draft, doc.hash, &handles);
        used.saved = std::mem::take(&mut doc.saved);
        used.saving = doc.saving.take();
        used.conflict = doc.conflict;
        *doc = used;
        if let Some(panel) = self.draft.as_mut() {
            panel.open = false;
        }
    }
}

impl App {
    /// Starts the panel on the provider and model last used for a read-only run.
    pub(super) fn open_draft(&self, modal: &mut TeamsModal) {
        let draft = modal.draft.get_or_insert_with(DraftState::default);
        draft.open = true;
        if draft.provider.is_none() {
            if let Some(&(provider, _)) = self.review_targets().first() {
                self.pick_draft_provider(draft, provider);
            }
        }
    }

    /// `provider`, on its saved model and effort, else its defaults.
    pub(super) fn pick_draft_provider(&self, draft: &mut DraftState, provider: ProviderId) {
        let (model_id, effort) = initial_choice(
            &self.provider_models(provider),
            &self.model_effort_levels(provider, ""),
            self.provider_default_model(provider),
            self.review_prefs.get(&provider),
        );
        draft.provider = Some(provider);
        draft.model_id = model_id;
        draft.effort = effort;
    }

    /// Sends the request in the panel; its answer comes back as `UiMsg::TeamDraft`.
    pub(super) fn ask_team_draft(&mut self, modal: &mut TeamsModal) {
        let handles = modal.handles();
        let current = modal
            .instructions
            .as_ref()
            .map(|doc| doc.text(&handles))
            .unwrap_or_default();
        let Some(team) = modal.form.as_ref().map(|f| f.id) else {
            return;
        };
        let Some(draft) = modal.draft.as_mut() else {
            return;
        };
        let request = draft.request.trim().to_string();
        let Some(provider) = draft.provider.filter(|_| !request.is_empty()) else {
            return;
        };
        draft.stop();
        draft.generation += 1;
        draft.error = None;
        draft.request.clear();
        draft.asking = Some(request.clone());
        let (model_id, effort, generation) =
            (draft.model_id.clone(), draft.effort, draft.generation);
        let (last, asked) = (draft.draft.clone(), draft.asked.clone());
        // The turn reads nothing it needs; a workspace the user has open is the folder it runs in.
        let cwd = self
            .memory_workspace()
            .map(|place| place.cwd)
            .unwrap_or_else(std::env::temp_dir);
        let path = self.settings_path().and_then(|p| {
            p.parent()
                .map(|dir| dir.join(&self.config.team_instructions_prompt))
        });
        let (cmd_tx, bridge) = (self.cmd_tx.clone(), self.bridge.clone());
        let model = model_id.clone();
        draft.running = Some(self.rt.spawn(async move {
            let read = tokio::task::spawn_blocking(move || {
                config::read_team_instructions_prompt(path.as_deref())
            })
            .await;
            let (base, warning) = read.unwrap_or_else(|e| {
                let bundled = config::BUNDLED_TEAM_INSTRUCTIONS_PROMPT.to_string();
                (bundled, Some(e.to_string()))
            });
            if let Some(warning) = warning {
                bridge.send(UiMsg::Warn(warning));
            }
            let prompt = draft_prompt(&base, &handles, &current, last.as_deref(), &asked, &request);
            let t = &crate::i18n::t().agents;
            let (reply, answer) = oneshot::channel();
            let (_keep_open, cancel) = watch::channel(false);
            let sent = cmd_tx.send(ManagerCmd::AskReadOnly {
                provider,
                model_id: Some(model),
                effort: Some(effort),
                cwd,
                prompt,
                cancel,
                reply,
            });
            let answer = match sent {
                Ok(()) => answer
                    .await
                    .unwrap_or_else(|_| Err(t.teams_draft_stopped.to_string()))
                    .map(|out| out.text),
                Err(_) => Err(t.teams_draft_stopped.to_string()),
            };
            bridge.send(UiMsg::TeamDraft {
                team,
                generation,
                answer,
            });
        }));
        self.remember_review_choice(provider, model_id, effort);
    }
}

/// The width of the provider and thinking pickers; the model's takes the rest of the row.
const PROVIDER_WIDTH: f32 = 140.0;
const EFFORT_WIDTH: f32 = 130.0;

/// The panel that takes the place of the editor while "Draft with AI" is on, `height` tall
/// whatever it shows, so the Save row under it never moves.
pub(super) fn panel(
    app: &App,
    ui: &mut egui::Ui,
    draft: &mut DraftState,
    handles: &[String],
    height: f32,
    actions: &mut Vec<Action>,
) {
    let t = &crate::i18n::t().agents;
    let top = ui.cursor().top();
    let targets = app.review_targets();
    if targets.is_empty() {
        ui.label(muted(t.teams_no_provider));
    } else {
        picker_row(app, ui, draft, &targets);
        ui.add_space(8.0);
        // A long request scrolls inside its box rather than pushing the draft down.
        let row = ui.text_style_height(&egui::TextStyle::Body);
        egui::ScrollArea::vertical()
            .id_salt("team_draft_request")
            .max_height(row * 3.0 + 8.0)
            .show(ui, |ui| {
                let example = handles.first().map_or("lead", String::as_str);
                named(
                    ui.add(
                        egui::TextEdit::multiline(&mut draft.request)
                            .desired_width(f32::INFINITY)
                            .desired_rows(2)
                            .hint_text((t.teams_draft_request_hint)(example)),
                    ),
                    t.teams_draft_request_field,
                );
            });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if draft.running.is_some() {
                ui.spinner();
                ui.label(muted(t.teams_draft_running));
                if ui.button(t.teams_draft_stop).clicked() {
                    actions.push(Action::StopDraft);
                }
            } else {
                let ready = draft.provider.is_some() && !draft.request.trim().is_empty();
                let label = if draft.draft.is_some() {
                    t.teams_draft_refine
                } else {
                    t.teams_draft_ask
                };
                if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                    actions.push(Action::AskDraft);
                }
            }
            let used = ui
                .add_enabled(
                    draft.draft.is_some(),
                    controls::primary_button(t.teams_draft_use),
                )
                .on_hover_text(t.teams_draft_use_tip);
            if used.clicked() {
                actions.push(Action::UseDraft);
            }
        });
        if let Some(error) = &draft.error {
            ui.add_space(8.0);
            ui.label(RichText::new(error).color(theme::danger()));
        }
    }
    if draft.draft.is_some() {
        ui.add_space(8.0);
        ui.label(muted(t.teams_draft_preview));
    }
    // The draft, whole and as the file will read, fills what is left and scrolls when longer.
    let left = (height - (ui.cursor().top() - top)).max(0.0);
    egui::ScrollArea::vertical()
        .id_salt("team_draft_preview")
        .max_height(left)
        .min_scrolled_height(left)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(text) = draft.draft.as_deref() {
                ui.add(
                    egui::Label::new(RichText::new(text).monospace())
                        .wrap()
                        .selectable(true),
                );
            }
        });
}

/// Provider, model and thinking effort side by side, each under its label, as the diff review
/// dialog shows them. A single provider stays shown, with nothing to pick.
fn picker_row(
    app: &App,
    ui: &mut egui::Ui,
    draft: &mut DraftState,
    targets: &[(ProviderId, &'static str)],
) {
    let ta = &crate::i18n::t().app;
    let ct = &crate::i18n::t().chat;
    let gap = ui.spacing().item_spacing.x;
    let models = draft
        .provider
        .map(|p| app.provider_models(p))
        .unwrap_or_default();
    let fallback = draft
        .provider
        .map(|p| app.model_effort_levels(p, ""))
        .unwrap_or_default();
    let efforts = effort_choices(&models, &draft.model_id, &fallback);
    let show_effort = efforts.iter().any(|e| *e != Effort::Default);
    let effort_room = if show_effort { EFFORT_WIDTH + gap } else { 0.0 };
    let model_width = ui.available_width() - PROVIDER_WIDTH - gap - effort_room;
    let mut picked = None;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            let title = crate::i18n::t().windows.mm_col_provider;
            ui.label(RichText::new(title).color(theme::text_muted()));
            let current = draft.provider;
            ui.add_enabled_ui(targets.len() > 1, |ui| {
                egui::ComboBox::from_id_salt("team_draft_provider")
                    .selected_text(current.map_or("", |p| app.provider_name(p)))
                    .width(PROVIDER_WIDTH)
                    .show_ui(ui, |ui| {
                        for (id, name) in targets {
                            if ui.selectable_label(current == Some(*id), *name).clicked() {
                                picked = Some(*id);
                            }
                        }
                    });
            });
        });
        if !models.is_empty() {
            ui.vertical(|ui| {
                ui.label(RichText::new(ta.review_modal_model).color(theme::text_muted()));
                let options: Vec<crate::ui::search_select::SearchOption<'_>> = models
                    .iter()
                    .map(|m| crate::ui::search_select::SearchOption {
                        id: &m.id,
                        label: &m.label,
                        tooltip: None,
                    })
                    .collect();
                let changed = crate::ui::search_select::SearchSelect {
                    id: ui.make_persistent_id("team_draft_model"),
                    placeholder: "",
                    search_hint: ct.model_search_hint,
                    empty_text: ct.model_search_empty,
                    hover_text: None,
                    width: model_width,
                    max_width: None,
                    popup_width: model_width.max(320.0),
                    allow_custom: false,
                    monospace: false,
                    icon: None,
                }
                .show_options(ui, &options, &mut draft.model_id, |_| false);
                let offered = effort_choices(&models, &draft.model_id, &fallback);
                if changed && !offered.contains(&draft.effort) {
                    draft.effort = Effort::Default;
                }
            });
        }
        if show_effort {
            ui.vertical(|ui| {
                ui.label(RichText::new(ta.review_modal_effort).color(theme::text_muted()));
                egui::ComboBox::from_id_salt("team_draft_effort")
                    .selected_text(effort_label(draft.effort))
                    .width(EFFORT_WIDTH)
                    .show_ui(ui, |ui| {
                        for e in &efforts {
                            ui.selectable_value(&mut draft.effort, *e, effort_label(*e));
                        }
                    });
            });
        }
    });
    if let Some(provider) = picked.filter(|p| draft.provider != Some(*p)) {
        app.pick_draft_provider(draft, provider);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_to_an_older_request_is_dropped() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let idle = || rt.spawn(async {});
        let mut draft = DraftState::default();
        draft.generation = 2;
        draft.asking = Some("shorter".into());
        draft.running = Some(idle());
        draft.on_answer(1, Ok("old".into()));
        assert!(draft.draft.is_none() && draft.running.is_some());
        draft.on_answer(2, Ok("```markdown\nAll.\n\n[#a-1]\nLead.\n```".into()));
        assert_eq!(draft.draft.as_deref(), Some("All.\n\n[#a-1]\nLead."));
        assert_eq!(draft.asked, ["shorter"]);
        // Once answered, a repeat is stale too.
        draft.on_answer(2, Ok("again".into()));
        assert_eq!(draft.draft.as_deref(), Some("All.\n\n[#a-1]\nLead."));
        // A failed request goes back to the field.
        draft.generation = 3;
        draft.asking = Some("in Spanish".into());
        draft.running = Some(idle());
        draft.on_answer(3, Err("no".into()));
        assert_eq!(
            (draft.request.as_str(), draft.error.as_deref()),
            ("in Spanish", Some("no"))
        );
    }

    /// `AskReadOnly` stops its turn when the receiver of its `reply` goes (`reply.closed()`), so a
    /// closed dialog must drop the task that holds it.
    #[test]
    fn closing_the_dialog_stops_a_turn_in_flight() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let (mut reply, answer) = oneshot::channel::<Result<String, String>>();
        let mut draft = DraftState::default();
        draft.running = Some(rt.spawn(async move {
            let _ = answer.await;
        }));
        let modal = TeamsModal {
            draft: Some(draft),
            ..TeamsModal::default()
        };
        // What the dialog does when it closes: nothing keeps it.
        drop(modal);
        let stopped = rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(5), reply.closed()).await
        });
        assert!(stopped.is_ok(), "the turn's answer is still awaited");
    }

    #[test]
    fn each_request_carries_the_handles_the_draft_and_what_was_asked() {
        let handles = ["lead".to_string(), "dev".to_string()];
        let asked = ["Two roles".to_string()];
        let prompt = draft_prompt(
            "Base.",
            &handles,
            "Old rules.",
            Some("[#lead]\nReview."),
            &asked,
            "Shorter",
        );
        let at = |what: &str| {
            prompt
                .find(what)
                .unwrap_or_else(|| panic!("{what}: {prompt}"))
        };
        assert_eq!(at("Base."), 0);
        assert!(at("#lead, #dev") < at("Old rules."));
        assert!(at("Old rules.") < at("[#lead]\nReview."));
        assert!(at("- Two roles") < at("The user's request:\nShorter"));
        let first = draft_prompt("Base.", &handles, "  ", None, &[], "Go");
        assert!(!first.contains("<instructions>") && !first.contains("<draft>"));
    }
}
