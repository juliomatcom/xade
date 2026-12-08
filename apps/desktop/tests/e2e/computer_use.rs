//! Computer Use: turned on for a session from the composer, stopped from the strip while it
//! drives, and turned off again. The driver is the fake one, so nothing here touches this
//! machine's desktop or the network.

use egui_kittest::kittest::Queryable;
use serde_json::json;
use xade::i18n::EN;
use xade_computer::{ComputerController, ControlMode, Driver, Host, Platform, Settings};

use crate::support::Xade;

fn fake_computer(dir: &std::path::Path) -> ComputerController {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/computer/tests/fake_cua_driver.py"
    );
    let driver = Driver {
        program: if cfg!(windows) { "python" } else { "python3" }.into(),
        prefix: vec![
            script.into(),
            "--fake-dir".into(),
            dir.to_string_lossy().into_owned(),
        ],
        app: None,
    };
    let host = Host {
        // No permissions to grant and no Wayland check with the fake driver.
        platform: Platform::MacOs,
        own_pids: Box::new(|| vec![std::process::id()]),
        idle_seconds: Box::new(|| None),
    };
    ComputerController::with(dir, Some(driver), host)
}

#[test]
fn computer_use_is_enabled_stopped_and_disabled_for_a_session() {
    let dir = tempfile::tempdir().expect("tempdir");
    let computer = fake_computer(dir.path());
    let mut x = Xade::start_with_computer([1280.0, 800.0], computer.clone());
    let t = &EN.agents;

    let pill_off = xade::icons::with(xade::icons::COMPUTER, t.computer_pill_off);
    let pill_on = xade::icons::with(xade::icons::COMPUTER, t.computer_pill_on);

    x.ui.get_by_label(&pill_off).click();
    x.wait_for("the driver check", |ui| {
        ui.query_by_label(&(t.computer_ready)(xade_computer::VERSION))
            .is_some()
    });
    x.ui.get_by_label(t.computer_foreground).click();
    x.settle();
    x.ui.get_by_label(t.computer_screenshots).click();
    x.settle();
    x.ui.get_by_label(t.computer_enable).click();
    x.wait_for("the pill to turn on", |ui| {
        ui.query_by_label(&pill_on).is_some()
    });

    let session = *x.ui.state().sessions.keys().next().expect("a session");
    assert_eq!(
        computer.settings(session),
        Some(Settings {
            mode: ControlMode::Foreground,
            allow_screenshots: false,
        })
    );
    let spawned = x.spawned_with_computer.clone();
    x.wait_until("a model process with the tool", |_| {
        spawned.lock().expect("spawns").last() == Some(&true)
    });

    // The model drives: the strip says so, and its Stop takes the computer back.
    let result = computer.call(session, &json!({"action": "observe"}));
    assert!(result.get("isError").is_none(), "{result}");
    let strip = (t.computer_strip)(t.computer_untitled, "Safari", t.computer_strip_foreground);
    x.wait_for("the Stop strip", |ui| ui.query_by_label(&strip).is_some());
    let chord = if cfg!(target_os = "macos") {
        "⌃⌥⇧K"
    } else {
        "Ctrl+Alt+Shift+K"
    };
    x.ui.get_by_label(&(t.computer_stop)(chord)).click();
    x.wait_for("the strip to go", |ui| ui.query_by_label(&strip).is_none());
    assert_eq!(computer.activity(), None);

    x.ui.get_by_label(&pill_on).click();
    x.wait_for("the dialog", |ui| {
        ui.query_by_label(t.computer_disable).is_some()
    });
    x.ui.get_by_label(t.computer_disable).click();
    x.wait_for("the pill to turn off", |ui| {
        ui.query_by_label(&pill_off).is_some()
    });
    assert_eq!(computer.settings(session), None);
    computer.shutdown();
}
