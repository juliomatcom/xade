//! Computer Use: turned on for a session from the composer, stopped from the strip while it
//! drives, and turned off again. The driver is the fake one, so nothing here touches this
//! machine's desktop or the network.

use std::time::Duration;

use egui_kittest::kittest::Queryable;
use serde_json::json;
use xade::i18n::EN;
use xade_computer::{ComputerController, ControlMode, Driver, Host, Platform, Settings};

use crate::support::Xade;

fn python() -> std::path::PathBuf {
    if cfg!(windows) {
        return "python".into();
    }
    // Avoid Apple's `/usr/bin/python3` xcrun shim when a direct binary exists (the e2e harness
    // strips PATH to `/usr/bin:/bin`, and the shim can take several seconds under parallel CI load).
    for candidate in [
        "/opt/homebrew/bin/python3",
        "/usr/local/bin/python3",
        "/usr/bin/python3",
    ] {
        let p = std::path::Path::new(candidate);
        if p.exists() {
            return p.to_path_buf();
        }
    }
    "python3".into()
}

fn fake_computer(dir: &std::path::Path) -> ComputerController {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/computer/tests/fake_cua_driver.py"
    );
    let driver = Driver {
        program: python(),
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
    // Starting the fake daemon + MCP client spawns Python three times; allow CI headroom.
    x.wait_up_to(Duration::from_secs(15), "the pill to turn on", |ui| {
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
    let strip = (t.computer_strip)(t.computer_untitled, "TextEdit", t.computer_strip_foreground);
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
    // Not just the button: a layout change while the check ends makes an aimed click miss. The
    // check first stops the running driver, which is slow on CI.
    x.wait_up_to(Duration::from_secs(15), "the driver check again", |ui| {
        ui.query_by_label(&(t.computer_ready)(xade_computer::VERSION))
            .is_some()
    });
    x.settle();
    x.ui.get_by_label(t.computer_disable).click();
    x.wait_for("the pill to turn off", |ui| {
        ui.query_by_label(&pill_off).is_some()
    });
    assert_eq!(computer.settings(session), None);
    computer.shutdown();
}
