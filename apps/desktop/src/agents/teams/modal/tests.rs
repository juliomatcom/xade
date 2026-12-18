//! Unit tests of `modal`.

#![allow(clippy::unwrap_used)]

use super::*;
use xade_core::ProviderId;

fn team(name: &str) -> SavedTeam {
    SavedTeam {
        id: TeamId::new(),
        name: name.into(),
        members: vec![SavedTeamMember {
            provider_id: ProviderId::Claude,
            model_id: "m".into(),
            effort: Effort::Default,
            name: String::new(),
        }],
    }
}

#[test]
fn typing_survives_reports_and_a_conflict_waits_for_a_choice() {
    let saved = team("QA");
    let sent = std::cell::RefCell::new(Vec::new());
    let cmd = |c| sent.borrow_mut().push(c);
    let mut modal = TeamsModal::default();
    modal.select(&saved, &cmd);
    assert!(matches!(sent.borrow()[..], [ManagerCmd::ReadTeamDetail(_)]));
    let all = std::slice::from_ref(&saved);
    assert!(!modal.dirty(all));

    modal.on_detail(saved.id, "file".into(), 1, String::new(), 0);
    modal.instructions.as_mut().unwrap().common = "typed".into();
    assert!(modal.dirty(all));
    modal.on_detail(saved.id, "reread".into(), 2, String::new(), 0);
    assert_eq!(modal.instructions.as_ref().unwrap().common, "typed");

    modal.instructions.as_mut().unwrap().saving = Some("typed".into());
    modal.on_instructions_conflict(saved.id);
    let i = modal.instructions.as_ref().unwrap();
    assert!(i.conflict && i.saving.is_none() && modal.dirty(all));
    modal.instructions.as_mut().unwrap().saving = Some("typed".into());
    modal.on_instructions_saved(saved.id, 3);
    assert!(!modal.dirty(all));
    // Another team's reports change nothing.
    modal.on_detail(TeamId::new(), "other".into(), 4, String::new(), 0);
    assert_eq!(modal.instructions.as_ref().unwrap().common, "typed");
}

#[test]
fn an_untouched_roster_follows_a_save_made_elsewhere_and_an_edited_one_stays() {
    let before = team("QA");
    let mut after = before.clone();
    after.members[0].effort = Effort::High;
    after.name = "QA 2".into();
    let cmd = |_| {};
    for edited in [false, true] {
        let mut modal = TeamsModal::default();
        modal.select(&before, &cmd);
        if edited {
            modal.form.as_mut().unwrap().members[0].model_id = "mine".into();
        }
        modal.on_team_saved(Some(&before), &after, &cmd);
        let form = modal.form.as_ref().unwrap();
        assert_eq!(form.members != after.members, edited);
        assert_eq!(modal.name, "QA 2");
    }
    // Deleting the shown team moves on to another.
    let mut modal = TeamsModal::default();
    modal.select(&before, &cmd);
    modal.on_team_deleted(before.id, std::slice::from_ref(&after), &cmd);
    assert_eq!(modal.selected, Some(after.id));
    modal.on_team_deleted(after.id, &[], &cmd);
    assert!(modal.selected.is_none() && modal.form.is_none());
}

#[test]
fn a_block_follows_its_member_through_a_rename_and_a_removal() {
    let mut saved = team("QA");
    saved.members = vec![saved.members[0].clone(); 3];
    let cmd = |_| {};
    let mut modal = TeamsModal::default();
    modal.select(&saved, &cmd);
    let file = "All\n\n[#m-1]\nOne\n\n[#M-3]\nThree\n\n[#gone]\nOld";
    modal.on_detail(saved.id, file.into(), 1, String::new(), 0);
    let doc = modal.instructions.as_ref().unwrap();
    assert_eq!(doc.orphans, [("gone".to_string(), "Old".to_string())]);
    assert!(!modal.instructions_dirty());

    // The first member gets a name; the second goes, so the third one's generated handle changes.
    modal.form.as_mut().unwrap().members[0].name = "lead".into();
    modal.form.as_mut().unwrap().members.remove(1);
    modal.instructions.as_mut().unwrap().remove_row(1);
    assert_eq!(modal.handles(), ["lead", "m-1"]);
    let doc = modal.instructions.as_ref().unwrap();
    assert_eq!(
        doc.text(&modal.handles()),
        "All\n\n[#lead]\nOne\n\n[#m-1]\nThree\n\n[#gone]\nOld"
    );
    assert!(modal.instructions_dirty());
}

/// One text the dialog painted: what it says, where (cut to its clip), and whether it was
/// elided.
struct Painted {
    text: String,
    rect: egui::Rect,
    /// The whole text's rect, before the clip.
    full: egui::Rect,
    elided: bool,
}

/// What a frame of the dialog paints on the Instructions tab of a team of three (the first one
/// named `lead`), after `prepare` set the dialog up.
fn instructions_frame(prepare: impl Fn(&App, &mut TeamsModal)) -> Vec<Painted> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("xade-teams-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
    let mut saved = team("QA");
    saved.members = vec![saved.members[0].clone(); 3];
    saved.members[0].name = "lead".into();
    let id = saved.id;
    app.saved_teams = vec![saved];
    app.open_teams(Some(id), Tab::Instructions);
    let mut modal = app.teams_modal.take().unwrap();
    modal.on_detail(id, "Be brief.".into(), 1, String::new(), 0);
    prepare(&app, &mut modal);
    app.teams_modal = Some(modal);
    let mut out = Vec::new();
    for _ in 0..4 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 1000.0),
            )),
            ..Default::default()
        };
        let mut full = ctx.run_ui(input, |ui| show(&mut app, ui.ctx()));
        full.textures_delta.clear();
        out.clear();
        fn walk(s: &egui::Shape, clip: egui::Rect, v: &mut Vec<Painted>) {
            match s {
                egui::Shape::Text(t) => {
                    let full = t.galley.rect.translate(t.pos.to_vec2());
                    let rect = full.intersect(clip);
                    if rect.is_positive() {
                        v.push(Painted {
                            text: t.galley.text().to_string(),
                            rect,
                            full,
                            elided: t.galley.elided,
                        });
                    }
                }
                egui::Shape::Vec(l) => l.iter().for_each(|s| walk(s, clip, v)),
                _ => {}
            }
        }
        full.shapes
            .iter()
            .for_each(|c| walk(&c.shape, c.clip_rect, &mut out));
    }
    let _ = std::fs::remove_dir_all(&dir);
    out
}

/// The text painted that contains `needle`.
fn painted<'a>(texts: &'a [Painted], needle: &str) -> &'a Painted {
    texts
        .iter()
        .find(|p| p.text.contains(needle))
        .unwrap_or_else(|| {
            let all: Vec<&str> = texts.iter().map(|p| p.text.as_str()).collect();
            panic!("no {needle:?} in {all:?}")
        })
}

/// The lowest text painted: the dialog's own bottom, as its content reaches it.
fn bottom(texts: &[Painted]) -> f32 {
    texts
        .iter()
        .map(|p| p.rect.bottom())
        .fold(f32::MIN, f32::max)
}

#[test]
fn the_draft_panel_keeps_the_note_whole_and_the_dialog_its_size() {
    let en = &crate::i18n::EN.agents;
    let closed = instructions_frame(|_, _| {});
    // The states of the panel: a long request typed, waiting, a long draft, an error.
    type Prepare = Box<dyn Fn(&App, &mut TeamsModal)>;
    let states: Vec<(&str, Prepare)> = vec![
        ("closed", Box::new(|_: &App, _: &mut TeamsModal| {})),
        (
            "long request",
            Box::new(|app: &App, modal: &mut TeamsModal| {
                app.open_draft(modal);
                modal.draft.as_mut().unwrap().request = "ask\n".repeat(30);
            }),
        ),
        (
            "waiting",
            Box::new(|app: &App, modal: &mut TeamsModal| {
                app.open_draft(modal);
                let draft = modal.draft.as_mut().unwrap();
                draft.running = Some(app.rt.spawn(std::future::pending()));
            }),
        ),
        (
            "long draft",
            Box::new(|app: &App, modal: &mut TeamsModal| {
                app.open_draft(modal);
                let text = format!("All.\n\n[#lead]\n{}", "line\n".repeat(80));
                modal.draft.as_mut().unwrap().draft = Some(text);
            }),
        ),
        (
            "error",
            Box::new(|app: &App, modal: &mut TeamsModal| {
                app.open_draft(modal);
                modal.draft.as_mut().unwrap().error = Some("No answer.".into());
            }),
        ),
    ];
    let size = bottom(&closed);
    for (state, prepare) in &states {
        let texts = instructions_frame(prepare);
        let note = painted(&texts, en.teams_instructions_note);
        assert!(!note.elided, "{state}: the note is cut short");
        let save = painted(&texts, en.teams_save);
        assert!(
            save.rect.bottom() <= note.rect.top(),
            "{state}: the note is beside Save"
        );
        assert!(
            (bottom(&texts) - size).abs() < 0.5,
            "{state}: the dialog ends at {} instead of {size}",
            bottom(&texts)
        );
    }
    let error = instructions_frame(&states[4].1);
    assert!(texts_have(&error, "No answer."));
}

fn texts_have(texts: &[Painted], needle: &str) -> bool {
    texts.iter().any(|p| p.text.contains(needle))
}

#[test]
fn the_draft_preview_shows_each_member_block() {
    let texts = instructions_frame(|app, modal| {
        app.open_draft(modal);
        let draft = modal.draft.as_mut().unwrap();
        draft.draft = Some("All: be brief.\n[#lead]\nPlan.\n[#m-1]\nBuild.".into());
    });
    let preview = painted(&texts, "[#m-1]");
    assert!(preview.text.contains("All: be brief.") && preview.text.contains("[#lead]\nPlan."));
    // A draft of a few lines shows whole, not cut after the part for everyone.
    assert!(
        (preview.rect.height() - preview.full.height()).abs() < 0.5,
        "the draft shows {} of {} points",
        preview.rect.height(),
        preview.full.height()
    );
}

#[test]
fn the_draft_pickers_share_one_row_and_the_example_names_a_member() {
    let ta = &crate::i18n::EN.app;
    let tw = &crate::i18n::EN.windows;
    let texts = instructions_frame(|app, modal| app.open_draft(modal));
    let provider = painted(&texts, tw.mm_col_provider).rect.top();
    for label in [ta.review_modal_model, ta.review_modal_effort] {
        if texts_have(&texts, label) {
            let top = painted(&texts, label).rect.top();
            assert!(
                (top - provider).abs() < 1.0,
                "{label} at {top}, Provider at {provider}"
            );
        }
    }
    assert!(texts_have(&texts, ta.review_modal_model));
    assert!(texts_have(&texts, "For example: #lead plans"));
}
