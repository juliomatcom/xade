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
