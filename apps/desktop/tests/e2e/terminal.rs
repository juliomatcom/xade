//! A terminal window.

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;

use crate::support::Xade;

/// Cmd+Shift+T opens a terminal in the workspace, what is typed runs in the configured shell,
/// and Cmd+W closes the window and ends the shell.
#[test]
fn a_terminal_runs_commands_and_closing_it_ends_the_shell() {
    // Absolute: the tests isolate `PATH` and `HOME`.
    let mut x = Xade::start_with_settings([1280.0, 800.0], r#"{"terminal_shell": "/bin/sh"}"#);
    x.send(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::T);
    // It has started once it shows a prompt.
    x.wait_until("the shell", |x| {
        x.ui.state()
            .terminal_screens()
            .iter()
            .any(|(pid, screen)| pid.is_some() && !screen.is_empty())
    });
    let pid = x.ui.state().terminal_screens()[0].0.unwrap();

    x.type_text("echo xade-$((40+2)) in $(basename \"$PWD\")");
    x.send(Modifiers::NONE, Key::Enter);
    x.wait_until("the command's output", |x| {
        x.ui.state().terminal_screens()[0]
            .1
            .contains("xade-42 in workspace")
    });

    x.send(Modifiers::COMMAND, Key::W);
    x.wait_for("the terminal window to close", |ui| {
        ui.state().terminal_screens().is_empty()
            && ui
                .query_by_label(xade::i18n::EN.workspace.term_close)
                .is_none()
    });
    x.wait_until("the shell to end", |_| !xade_core::proc::pid_alive(pid));
}
