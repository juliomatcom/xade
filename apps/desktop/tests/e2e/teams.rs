//! Saved teams: composed in the Teams dialog and started from the Multi dialog, or saved from a
//! running Multi-Session and deleted afterwards.

use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use xade::icons;

use crate::support::Xade;

/// A team made in the Teams dialog, with instructions and a memory, starts from the Multi
/// dialog with its instructions at the top of the first prompt; a copy takes everything along.
#[test]
fn a_team_is_composed_started_and_copied() {
    let mut x = Xade::start(&[("README.md", "hi")], [1280.0, 800.0]);
    x.ui.get_by_label(icons::MENU).click();
    x.settle();
    x.ui.get_by_label(&icons::with(
        icons::MULTI,
        xade::i18n::EN.windows.menu_teams,
    ))
    .click();
    x.settle();
    x.ui.get_by_label(&icons::with(icons::PLUS, xade::i18n::EN.agents.teams_new))
        .click();
    x.settle();
    x.fill(xade::i18n::EN.agents.teams_name_field, "Crew");
    x.ui.get_by_label(xade::i18n::EN.agents.teams_save).click();
    x.wait_for("the saved team", |ui| {
        ui.query_by_label("New team (unsaved)").is_none()
    });

    x.ui.get_by_label(xade::i18n::EN.agents.teams_tab_instructions)
        .click();
    x.wait_for("the instructions editor", |ui| {
        ui.query_by_label(xade::i18n::EN.agents.teams_instructions_field)
            .is_some()
    });
    x.fill(
        xade::i18n::EN.agents.teams_instructions_field,
        "#fake-model-1 leads.",
    );
    x.press(Modifiers::COMMAND, Key::S);
    x.wait_until("the instructions on disk", |x| {
        x.team_files("instructions.md") == ["#fake-model-1 leads."]
    });

    x.ui.get_by_label(xade::i18n::EN.agents.teams_tab_memory)
        .click();
    x.wait_for("the memory editor", |ui| {
        ui.query_by_label(xade::i18n::EN.agents.teams_memory_field)
            .is_some()
    });
    x.fill(
        xade::i18n::EN.agents.teams_memory_field,
        "## Style\nBe terse.",
    );
    x.press(Modifiers::COMMAND, Key::S);
    x.wait_until("the team memory on disk", |x| {
        x.team_memories() == ["## Style\nBe terse."]
    });
    x.ui.get_by_label(xade::i18n::EN.app.dialog_close).click();
    x.settle();

    x.ui.get_by_label(xade::i18n::EN.windows.top_multi).click();
    x.settle();
    x.ui.get_all_by_role(egui::accesskit::Role::ComboBox)
        .find(|n| format!("{n:?}").contains("one-off"))
        .expect("the team dropdown")
        .click();
    x.settle();
    x.ui.get_by_label_contains("Crew   #").click();
    x.settle();
    x.ui.get_by_label(xade::i18n::EN.windows.mm_start).click();
    let crew_menu = icons::with(icons::MULTI, "Crew");
    x.wait_for("the team's window", |ui| {
        ui.query_by_label(&crew_menu).is_some()
    });
    x.write_where(xade::i18n::EN.windows.multi_tab_team, "#fake-model-1: go");
    x.press(Modifiers::COMMAND, Key::Enter);
    x.wait_until("the first prompt", |x| !x.prompts().is_empty());
    let prompt = x.prompts()[0].clone();
    let at = |what: &str| {
        prompt
            .find(what)
            .unwrap_or_else(|| panic!("no {what} in {prompt}"))
    };
    assert_eq!(at("[Team Instructions]\n#fake-model-1 leads."), 0);
    assert!(at("[Team Session Instructions]") < at("[Xade Memory]"));
    assert!(prompt.contains("Team:\n## Style\nBe terse.\n"), "{prompt}");

    x.ui.get_by_label(&crew_menu).click();
    x.settle();
    x.ui.get_by_label(xade::i18n::EN.windows.multi_edit_team)
        .click();
    x.settle();
    x.ui.get_by_label(&icons::with(icons::COPY, xade::i18n::EN.agents.teams_copy))
        .click();
    x.wait_for("the copy in the list", |ui| {
        ui.query_by_label("Crew").is_some()
    });
    x.wait_until("the copy's files", |x| x.team_files("team.json").len() == 2);
    let rosters = x.team_files("team.json");
    assert!(rosters.iter().any(|r| r.contains("\"Crew copy\"")));
    assert_eq!(
        x.team_files("instructions.md"),
        ["#fake-model-1 leads.", "#fake-model-1 leads."]
    );
    assert_eq!(x.team_memories(), ["## Style\nBe terse."; 2]);
}

/// A one-off saved from its header takes `/remember -t` at once; deleting the team leaves the
/// chat, which opens again as a one-off.
#[test]
fn a_running_team_is_saved_and_then_deleted() {
    let mut x = Xade::start(&[("README.md", "hi")], [1280.0, 800.0]);
    x.ui.get_by_label(xade::i18n::EN.windows.top_multi).click();
    x.settle();
    x.ui.get_by_label(xade::i18n::EN.windows.mm_start).click();
    x.wait_for("the window", |ui| {
        ui.query_by_label(xade::i18n::EN.windows.multi_save_team)
            .is_some()
    });
    x.ui.get_by_label(xade::i18n::EN.windows.multi_save_team)
        .click();
    // The name field appears, then takes the keyboard.
    x.ui.run_ok();
    x.ui.run_ok();
    x.type_text("Keepers");
    x.press(Modifiers::NONE, Key::Enter);
    let keepers_menu = icons::with(icons::MULTI, "Keepers");
    x.wait_for("the badge", |ui| ui.query_by_label(&keepers_menu).is_some());
    // Just saved, the session has nothing to save back to the team.
    x.ui.get_by_label(&keepers_menu).click();
    x.settle();
    assert!(
        x.ui.get_by_label(xade::i18n::EN.windows.multi_save_to_team)
            .accesskit_node()
            .is_disabled(),
        "saving to the team is on with nothing changed"
    );
    x.ui.get_by_label(&keepers_menu).click();
    x.settle();
    x.write_where(
        xade::i18n::EN.windows.multi_tab_team,
        "/remember -t lead: first",
    );
    x.press(Modifiers::COMMAND, Key::Enter);
    x.wait_for("the answer", |ui| {
        ui.query_by_label("Remembered · lead").is_some()
    });
    assert_eq!(x.team_memories(), ["- lead: first\n"]);
    x.write_where(xade::i18n::EN.windows.multi_tab_team, "hello team");
    x.press(Modifiers::COMMAND, Key::Enter);
    // The echoing model repeats the team note's tags, so broadcasts may follow.
    x.wait_until("both members' prompts", |x| x.prompts().len() >= 2);

    x.ui.get_by_label(&keepers_menu).click();
    x.settle();
    x.ui.get_by_label(xade::i18n::EN.windows.multi_edit_team)
        .click();
    x.settle();
    x.ui.get_by_label(&icons::with(
        icons::TRASH,
        xade::i18n::EN.agents.teams_delete,
    ))
    .click();
    x.settle();
    x.ui.get_by_label(xade::i18n::EN.app.delete_button).click();
    x.wait_until("the files to go", |x| {
        x.team_files("team.json").is_empty() && x.team_memories().is_empty()
    });
    x.wait_for("an empty list", |ui| {
        ui.query_by_label("No saved teams yet.").is_some()
    });
    x.ui.get_by_label(xade::i18n::EN.app.dialog_close).click();
    x.settle();

    x.press(Modifiers::COMMAND, Key::W);
    x.wait_for("the window to close", |ui| {
        ui.query_by_label(xade::i18n::EN.windows.multi_tab_team)
            .is_none()
    });
    x.ui.get_by_label(&icons::with(icons::HOME, xade::i18n::EN.windows.top_home))
        .click();
    x.wait_for("the card on Home", |ui| {
        ui.query_by_label_contains("#fake-model-1 \u{00B7} #fake-model-2")
            .is_some()
    });
    x.ui.get_by_label_contains("#fake-model-1 \u{00B7} #fake-model-2")
        .click();
    x.wait_for("the chat, a one-off again", |ui| {
        ui.query_by_label(xade::i18n::EN.windows.multi_save_team)
            .is_some()
            && ui
                .query_all_by_label_contains("hello team")
                .next()
                .is_some()
    });
}
