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
    modal.instructions.as_mut().unwrap().text = "typed".into();
    assert!(modal.dirty(all));
    modal.on_detail(saved.id, "reread".into(), 2, String::new(), 0);
    assert_eq!(modal.instructions.as_ref().unwrap().text, "typed");

    modal.instructions.as_mut().unwrap().saving = Some("typed".into());
    modal.on_instructions_conflict(saved.id);
    let i = modal.instructions.as_ref().unwrap();
    assert!(i.conflict && i.saving.is_none() && modal.dirty(all));
    modal.instructions.as_mut().unwrap().saving = Some("typed".into());
    modal.on_instructions_saved(saved.id, 3);
    assert!(!modal.dirty(all));
    // Another team's reports change nothing.
    modal.on_detail(TeamId::new(), "other".into(), 4, String::new(), 0);
    assert_eq!(modal.instructions.as_ref().unwrap().text, "typed");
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

/// Every text a frame of the dialog paints, with its rect, for a saved team of `members`.
fn dialog_texts(members: usize, tab: Tab) -> Vec<(String, egui::Rect)> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("xade-teams-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = egui::Context::default();
    crate::settings::theme::apply(&ctx);
    let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
    let mut saved = team("QA");
    saved.members = (0..members).map(|_| saved.members[0].clone()).collect();
    let id = saved.id;
    app.saved_teams = vec![saved];
    app.open_teams(Some(id), tab);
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
        // What is clipped away (the rows under a list's fold) does not count.
        fn walk(s: &egui::Shape, clip: egui::Rect, v: &mut Vec<(String, egui::Rect)>) {
            match s {
                egui::Shape::Text(t) => {
                    let rect = t.galley.rect.translate(t.pos.to_vec2()).intersect(clip);
                    if rect.is_positive() {
                        v.push((t.galley.text().to_string(), rect));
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

/// The text drawn that contains `needle`.
fn find(texts: &[(String, egui::Rect)], needle: &str) -> egui::Rect {
    texts
        .iter()
        .find(|(t, _)| t.contains(needle))
        .unwrap_or_else(|| panic!("no {needle:?} in {texts:?}"))
        .1
}

#[test]
fn a_member_row_reads_as_an_input_under_column_titles() {
    let windows = &crate::i18n::EN.windows;
    let texts = dialog_texts(2, Tab::Members);
    let title = find(&texts, windows.mm_col_handle);
    let pencils: Vec<_> = texts
        .iter()
        .filter(|(t, _)| t == crate::ui::icons::RENAME)
        .collect();
    // One pencil per blank name, each in a row under the titles.
    assert_eq!(pencils.len(), 2, "{texts:?}");
    assert!(pencils.iter().all(|(_, r)| r.top() > title.bottom()));
    assert!(texts.iter().filter(|(t, _)| t == "#").count() >= 2);
}
